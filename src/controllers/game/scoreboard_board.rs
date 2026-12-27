//! Scoreboard computation (dynamic scoring + blood + timelines + build_scoreboard)
//! — split from scoreboard.rs to stay under the 1000-line rule.
use super::*;

#[cfg(test)]
#[path = "scoreboard/fractional_tests.rs"]
mod fractional_tests;

type FirstSolve = (DateTime<Utc>, Option<Uuid>);
type SolvesByParticipation = HashMap<i32, HashMap<i32, FirstSolve>>;
type EligibleSolve = (DateTime<Utc>, i32, i32, bool, bool, Option<Uuid>);

const FIRST_SOLVE_SCOREBOARD_SQL: &str = r#"SELECT submission.participation_id, submission.challenge_id,
              submission.submit_time_utc, submission.user_id
         FROM "FirstSolves" first_solve
         JOIN "Submissions" submission
           ON submission.id = first_solve.submission_id
          AND submission.participation_id = first_solve.participation_id
          AND submission.challenge_id = first_solve.challenge_id
         JOIN "Games" game
           ON game.id = submission.game_id
          AND submission.submit_time_utc >= game.start_time_utc
          AND submission.submit_time_utc < game.end_time_utc
         JOIN "GameChallenges" challenge
           ON challenge.id = submission.challenge_id
          AND challenge.game_id = submission.game_id
          AND challenge.is_enabled
          AND challenge.review_status = $3
        WHERE submission.game_id = $1 AND submission.status = $2"#;

#[path = "scoreboard/math.rs"]
mod math;
#[cfg(test)]
use math::calculate_challenge_score;
use math::solve_contribution;
pub(crate) use math::{calculate_fractional_challenge_score, maximum_jeopardy_contribution};

fn compare_scoreboard_rows(
    a: &(ScoreboardItem, DateTime<Utc>),
    b: &(ScoreboardItem, DateTime<Utc>),
) -> std::cmp::Ordering {
    b.0.score
        .cmp(&a.0.score)
        .then_with(|| a.1.cmp(&b.1))
        .then_with(|| a.0.id.cmp(&b.0.id))
}

fn may_rank_overall(division_id: Option<i32>, defaults: &HashMap<i32, i32>) -> bool {
    match division_id {
        None => true,
        Some(id) => defaults.get(&id).is_some_and(|permissions| {
            GamePermission(*permissions).contains(GamePermission::RANK_OVERALL)
        }),
    }
}

/// Fold a scoreboard item's (submit-time-ordered) solves into a cumulative
/// `{time, score}` series — one RSCTF `TopTimeLine`.
fn build_timeline_series(item: &ScoreboardItem, steps: Option<&Vec<(DateTime<Utc>, i32)>>) -> Json {
    let mut acc: i64 = 0;
    let mut events = steps.cloned().unwrap_or_else(|| {
        item.solved_challenges
            .iter()
            .map(|c| (c.time, c.score))
            .collect()
    });
    events.sort_by_key(|event| event.0);
    let series: Vec<Json> = events
        .iter()
        .map(|(time, score)| {
            acc += i64::from(*score);
            serde_json::json!({ "time": time.timestamp_millis(), "score": acc })
        })
        .collect();
    serde_json::json!({ "id": item.id, "name": item.name, "items": series })
}

/// Compute the scoreboard with dynamic (decayed) per-challenge scoring and
/// first/second/third-blood bonuses, mirroring RSCTF `GameRepository.GenScoreboard`:
/// each challenge's current worth decays with its distinct-team solve count, the
/// three earliest eligible solvers earn the blood bonus, and every team's score is
/// the sum of its (blood-adjusted) contributions. Ranking is preserved (score
/// desc, then earlier last-accepted submission first); `timelines` carries the
/// cumulative series for the top teams overall and per division.
/// Cache TTL for a computed scoreboard rendering. Short: a jeopardy solve does not
/// event-flush the cache, so this bounds solve-visibility staleness, while still
/// collapsing every client's ~10s `/details` + `/scoreboard` poll into at most one
/// full recompute per variant per window (they were recomputed on every request).
pub(super) const SCOREBOARD_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);
const PARTICIPANT_INDEX_MAX_GAMES: usize = 256;

#[derive(Clone)]
struct ParticipantScoreboardIndex {
    expires_at: std::time::Instant,
    items: std::sync::Arc<HashMap<i32, ScoreboardItem>>,
}

static PARTICIPANT_SCOREBOARD_INDEX: std::sync::LazyLock<
    std::sync::RwLock<HashMap<String, ParticipantScoreboardIndex>>,
> = std::sync::LazyLock::new(Default::default);

static PARTICIPANT_SCOREBOARD_SF: std::sync::LazyLock<
    crate::utils::single_flight::SingleFlight<Option<ParticipantScoreboardIndex>>,
> = std::sync::LazyLock::new(crate::utils::single_flight::SingleFlight::new);

fn participant_index_from_board(board: &ScoreboardModel) -> ParticipantScoreboardIndex {
    ParticipantScoreboardIndex {
        expires_at: std::time::Instant::now() + SCOREBOARD_CACHE_TTL,
        items: std::sync::Arc::new(
            board
                .items
                .iter()
                .cloned()
                .map(|item| (item.id, item))
                .collect(),
        ),
    }
}

fn participant_index_get(key: &str) -> Option<ParticipantScoreboardIndex> {
    let now = std::time::Instant::now();
    let cached = PARTICIPANT_SCOREBOARD_INDEX
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(key)
        .filter(|entry| entry.expires_at > now)
        .cloned();
    if cached.is_some() {
        return cached;
    }
    PARTICIPANT_SCOREBOARD_INDEX
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .retain(|_, entry| entry.expires_at > now);
    None
}

fn participant_index_store(key: String, index: ParticipantScoreboardIndex) {
    let mut cache = PARTICIPANT_SCOREBOARD_INDEX
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let now = std::time::Instant::now();
    cache.retain(|_, entry| entry.expires_at > now);
    if cache.len() >= PARTICIPANT_INDEX_MAX_GAMES && !cache.contains_key(&key) {
        if let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, entry)| entry.expires_at)
            .map(|(key, _)| key.clone())
        {
            cache.remove(&oldest);
        }
    }
    cache.insert(key, index);
}

/// Versioned cache keys keep a rolling old standard-scoreboard replica (which
/// expects raw JSON) from serving the new atomic bundle as JSON. Cron/team/admin
/// invalidation removes both this namespace and the preceding raw namespace.
pub(super) fn scoreboard_cache_key(g: &game::Model, is_monitor: bool) -> String {
    if is_monitor {
        format!("_ScoreBoardWireV2_{}", g.id)
    } else {
        format!("_ScoreBoardWireV2Frozen_{}", g.id)
    }
}

/// The scoreboard's wire body as one atomic raw/gzip/Brotli cache bundle.
///
/// Our success responses are the **raw model** (no envelope), so the bundle's
/// identity slice remains the exact response body. A hit skips both the
/// `deserialize -> Model -> re-serialize` round-trip and compression; the hot
/// `/scoreboard` handler selects a zero-copy identity/gzip/Brotli slice. The
/// public variant is freeze-aware *inside*
/// [`build_scoreboard`], so a cached copy can never leak post-freeze solves (only
/// ever up to `SCOREBOARD_CACHE_TTL` stale).
/// Coalesces concurrent scoreboard recomputes so a cache-TTL-expiry stampede
/// doesn't dogpile the DB — at 500 clients, every request in flight when the 5s
/// cache expired used to rebuild the board (an all-submissions scan + scoring)
/// simultaneously, spiking Postgres. Now one caller rebuilds per key, the rest
/// await its bundle.
static SCOREBOARD_SF: std::sync::LazyLock<
    crate::utils::single_flight::SingleFlight<Option<bytes::Bytes>>,
> = std::sync::LazyLock::new(crate::utils::single_flight::SingleFlight::new);

#[cfg(test)]
use crate::services::game_cache::game_row_cache_generation;
pub(crate) use crate::services::game_cache::invalidate_game_row_cache;

async fn cached_scoreboard_bundle(st: &SharedState, key: &str) -> Option<bytes::Bytes> {
    let bytes = st.cache.get(key).await?;
    if super::scoreboard_encoding::valid_bundle(&bytes) {
        return Some(bytes);
    }
    tracing::warn!(
        cache_key = key,
        "evicting corrupt standard scoreboard cache entry"
    );
    st.cache.remove(key).await;
    None
}

/// The scoreboard's atomic encoding bundle, from cache or freshly built. On a
/// hit the returned `Bytes` is a refcount clone and the handler selects the
/// negotiated representation without hashing or recompressing it.
pub(crate) async fn build_scoreboard_bundle(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
) -> AppResult<bytes::Bytes> {
    let key = scoreboard_cache_key(g, is_monitor);
    if let Some(bytes) = cached_scoreboard_bundle(st, &key).await {
        return Ok(bytes);
    }
    // Miss: single-flight the rebuild. A failed leader is broadcast as one
    // failure; followers must not turn it into a synchronized recompute herd.
    let (st2, g2, key2) = (st.clone(), g.clone(), key.clone());
    let coalesced = SCOREBOARD_SF
        .run(&key, move || async move {
            // Another leader may have just populated the cache.
            if let Some(bytes) = cached_scoreboard_bundle(&st2, &key2).await {
                return Some(bytes);
            }
            let (model, built) = encode_current_scoreboard(&st2, &g2, is_monitor)
                .await
                .ok()?;
            participant_index_store(key2.clone(), participant_index_from_board(&model));
            if built.cacheable {
                let ttl = super::scoreboard_encoding::final_or_live_cache_ttl(
                    !g2.practice_mode && Utc::now() >= g2.end_time_utc,
                    SCOREBOARD_CACHE_TTL,
                );
                st2.cache.set(&key2, &built.bytes, Some(ttl)).await;
            }
            Some(built.bytes)
        })
        .await;
    coalesced.ok_or_else(|| AppError::internal("scoreboard cache fill failed"))
}

pub(super) async fn encode_current_scoreboard(
    st: &SharedState,
    game: &game::Model,
    monitor: bool,
) -> AppResult<(ScoreboardModel, super::scoreboard_encoding::BuiltBoardBody)> {
    let model = build_scoreboard(st, game, monitor).await?;
    let (model, raw) = tokio::task::spawn_blocking(move || {
        let raw =
            serde_json::to_vec(&model).map_err(|error| AppError::internal(error.to_string()))?;
        Ok::<_, AppError>((model, bytes::Bytes::from(raw)))
    })
    .await
    .map_err(|error| AppError::internal(error.to_string()))??;
    let built = super::scoreboard_encoding::build_stable_bundle(
        raw,
        scoreboard_cache_key(game, monitor),
        b"\"updateTimeUtc\":",
    )
    .await?;
    Ok((model, built))
}

pub(super) fn index_scoreboard(key: String, model: &ScoreboardModel) {
    participant_index_store(key, participant_index_from_board(model));
}

/// Identity JSON for internal projections. The body slice is zero-copy even
/// though the shared cache entry also carries negotiated encodings and a stable
/// validator.
pub(crate) async fn build_scoreboard_json(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
) -> AppResult<bytes::Bytes> {
    let bundle = build_scoreboard_bundle(st, g, is_monitor).await?;
    super::scoreboard_encoding::identity_body(bundle)
}

/// [`build_scoreboard_json`] as a deserialized [`ScoreboardModel`], for callers
/// that project the board (`/solvers`, `/details`). A deserialize failure (schema
/// drift) is a safe miss → recompute.
pub(crate) async fn build_scoreboard_cached(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
) -> AppResult<ScoreboardModel> {
    let bytes = build_scoreboard_json(st, g, is_monitor).await?;
    serde_json::from_slice::<ScoreboardModel>(&bytes).map_err(|e| AppError::internal(e.to_string()))
}

/// Return one participant row without making every caller deserialize and scan
/// the event-wide scoreboard. One replica builds this bounded index per shared
/// scoreboard generation; synchronized misses coalesce on the scoreboard key.
pub(crate) async fn build_participant_scoreboard_item(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
    team_id: i32,
) -> AppResult<Option<ScoreboardItem>> {
    let key = scoreboard_cache_key(g, is_monitor);
    if let Some(index) = participant_index_get(&key) {
        return Ok(index.items.get(&team_id).cloned());
    }

    let st = st.clone();
    let game = g.clone();
    let flight_key = key.clone();
    let index = PARTICIPANT_SCOREBOARD_SF
        .run(&key, move || async move {
            if let Some(index) = participant_index_get(&flight_key) {
                return Some(index);
            }
            let bytes = build_scoreboard_json(&st, &game, is_monitor).await.ok()?;
            if let Some(index) = participant_index_get(&flight_key) {
                return Some(index);
            }
            let board = serde_json::from_slice::<ScoreboardModel>(&bytes).ok()?;
            let index = participant_index_from_board(&board);
            participant_index_store(flight_key, index.clone());
            Some(index)
        })
        .await
        .ok_or_else(|| AppError::internal("participant scoreboard index fill failed"))?;
    Ok(index.items.get(&team_id).cloned())
}

pub(crate) async fn build_scoreboard(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
) -> AppResult<ScoreboardModel> {
    score_with_exclusion(st, g, is_monitor, None).await
}

pub(super) async fn score_with_exclusion(
    st: &SharedState,
    g: &game::Model,
    is_monitor: bool,
    raw_challenge: Option<i32>,
) -> AppResult<ScoreboardModel> {
    let _timer = crate::services::observability::SCOREBOARD_REBUILD.timer();
    let game_id = g.id;

    // Accepted participations.
    let parts = participation::Entity::find()
        .filter(participation::Column::GameId.eq(game_id))
        .filter(participation::Column::Status.eq(ParticipationStatus::Accepted))
        .all(&st.db)
        .await?;

    // Challenge columns and scoring metadata have ONE eligibility source. Disabled
    // or rejected rows are absent from both presentation and every scoring fold,
    // so an old accepted submission can never survive as a hidden point/cell.
    let challenges = game_challenge::Entity::find()
        .filter(game_challenge::Column::GameId.eq(game_id))
        .filter(game_challenge::Column::IsEnabled.eq(true))
        .filter(game_challenge::Column::ReviewStatus.eq(ChallengeReviewStatus::Active))
        .order_by_asc(game_challenge::Column::Category)
        .order_by_asc(game_challenge::Column::Title)
        .order_by_asc(game_challenge::Column::Id)
        .all(&st.db)
        .await?;
    let (mut challenges_map, challenge_count) = build_challenges_map(&challenges);
    let meta_of: HashMap<i32, &game_challenge::Model> =
        challenges.iter().map(|c| (c.id, c)).collect();
    let cutoff = crate::utils::scoring::public_scoreboard_frozen(
        g.freeze_time_utc,
        g.end_time_utc,
        Utc::now(),
        is_monitor,
    )
    .then_some(g.freeze_time_utc)
    .flatten();
    let policies = crate::services::challenge_scoring::read_policies(
        st.pg(),
        game_id,
        ChallengeType::StaticAttachment,
        cutoff,
        raw_challenge,
    )
    .await?;
    let mut progress = crate::services::static_flags::snapshots(
        st.pg(),
        crate::services::static_flags::GameId(game_id),
        cutoff,
    )
    .await?;

    // FirstSolves is the canonical one-row-per-team-and-challenge accepted set.
    // Joining back to its submission provides the timestamp/user; joining Games
    // enforces the official [start, end) score window even when practice mode lets
    // players keep submitting after close. This bounds the hot read by teams ×
    // challenges instead of the unbounded submission history. The redundant key
    // joins fail closed if legacy data is inconsistent; the Rust map below remains
    // a defensive uniqueness guard.
    let subs: Vec<(i32, i32, DateTime<Utc>, Option<Uuid>)> =
        sqlx::query_as(FIRST_SOLVE_SCOREBOARD_SQL)
            .bind(game_id)
            .bind(AnswerResult::Accepted as i16)
            .bind(ChallengeReviewStatus::Active as i16)
            .fetch_all(st.pg())
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;

    // participation_id -> (challenge_id -> (earliest solve time, that solve's user_id)).
    // RSCTF's `FirstSolve` snapshot carries UserName, so we track the submitting user
    // of the earliest accepted submission and surface it on the ChallengeItem.
    let mut solved: SolvesByParticipation = HashMap::new();
    for (participation_id, challenge_id, submit_time_utc, user_id) in &subs {
        if cutoff.is_some_and(|cut| *submit_time_utc >= cut)
            || meta_of.get(challenge_id).is_some_and(|c| {
                c.deadline_utc.is_some_and(|end| *submit_time_utc > end)
                    && (c.flag_solve_mode == crate::utils::enums::FlagSolveMode::Required
                        || progress.contains_key(&(*participation_id, *challenge_id)))
            })
        {
            continue;
        }
        let per = solved.entry(*participation_id).or_default();
        per.entry(*challenge_id)
            .and_modify(|(t, u)| {
                if *submit_time_utc < *t {
                    *t = *submit_time_utc;
                    *u = *user_id;
                }
            })
            .or_insert((*submit_time_utc, *user_id));
    }
    // A later completion can use a different flag policy. A post-freeze or
    // late completion must never hide the earlier eligible partial credit.
    for (&(part, cid), snapshot) in &mut progress {
        let per = solved.entry(part).or_default();
        if let Some(&(time, _)) = per.get(&cid) {
            snapshot.complete(time);
        } else {
            per.insert(cid, (snapshot.time, snapshot.user));
        }
    }

    // Resolve the submitting users to display names (RSCTF `ChallengeItem.UserName`).
    // Collect to an owned Vec first: passing a lazy iterator that borrows `solved`
    // into the async `user_name_map` over-constrains the returned future's lifetime
    // (the handler then fails axum's `for<'a>` Handler bound — "FnOnce not general").
    let solve_user_ids: Vec<Uuid> = solved
        .values()
        .flat_map(|per| per.values().filter_map(|(_, u)| *u))
        .collect();
    let user_names = user_name_map(st, solve_user_ids.into_iter()).await?;

    // The game's divisions (top-level `divisions` list; RSCTF `DivisionItem`: id + name).
    let divisions = division::Entity::find()
        .filter(division::Column::GameId.eq(game_id))
        .order_by_asc(division::Column::Id)
        .all(&st.db)
        .await?;
    let divisions_json: Vec<Json> = divisions
        .iter()
        .map(|d| serde_json::json!({ "id": d.id, "name": d.name }))
        .collect();

    // Division permission maps (RSCTF `CheckDivisionPermission`): a division's
    // per-challenge override, else its default. Preloaded once to avoid a query per
    // solve. `division_challenge_config` is keyed `(division_id, challenge_id)` with
    // no game_id column, so scope it by the game's division ids.
    let default_perms: HashMap<i32, i32> = divisions
        .iter()
        .map(|d| (d.id, d.default_permissions))
        .collect();
    let div_ids: Vec<i32> = divisions.iter().map(|d| d.id).collect();
    let mut div_challenge_perms: HashMap<(i32, i32), i32> = HashMap::new();
    if !div_ids.is_empty() {
        let cfgs = division_challenge_config::Entity::find()
            .filter(division_challenge_config::Column::DivisionId.is_in(div_ids))
            .all(&st.db)
            .await?;
        for c in cfgs {
            div_challenge_perms.insert((c.division_id, c.challenge_id), c.permissions);
        }
    }
    // Effective `GamePermission` for a participation's division on a challenge.
    // A genuine no-division participation keeps ALL. A stale/mismatched division
    // id fails closed; treating it as no division would silently grant every bit.
    let perm_of = |division_id: Option<i32>, chal_id: i32| -> GamePermission {
        let Some(div_id) = division_id else {
            return GamePermission(GamePermission::ALL);
        };
        if let Some(p) = div_challenge_perms.get(&(div_id, chal_id)) {
            return GamePermission(*p);
        }
        if let Some(p) = default_perms.get(&div_id) {
            return GamePermission(*p);
        }
        GamePermission(0)
    };

    let team_names = team_name_map(st, parts.iter().map(|p| p.team_id)).await?;
    let team_avatars = team_avatar_map(st, parts.iter().map(|p| p.team_id)).await?;
    let part_team: HashMap<i32, i32> = parts.iter().map(|p| (p.id, p.team_id)).collect();

    // ICPC freeze: a non-monitor viewing the game inside `[FreezeTimeUtc, EndTimeUtc)`
    // gets the FROZEN projection — post-freeze solves are fully invisible (they don't
    // contribute to dynamic solve counts, blood, ranks, or timelines). Monitors always
    // see the live board. Mirrors RSCTF `GameController.Scoreboard` + `GenScoreboard`.
    let is_frozen_view = cutoff.is_some();

    // Per-snapshot eligibility (RSCTF `GenScoreboard`): a solve is "valid" when it lands
    // inside the game window and before the challenge deadline; the division's
    // GamePermission then gates GetScore / AffectDynamicScore / GetBlood independently.
    // `accepted_count` (the dynamic solve count) is driven by AffectDynamicScore, not
    // GetScore. Practice mode keeps challenges playable after close, but official
    // standings and dynamic decay always remain inside the event window.
    let mut accepted_count: HashMap<i32, i32> = HashMap::new();
    let mut effective_numerators: HashMap<i32, BTreeMap<u32, u64>> = HashMap::new();
    // (time, part_id, chal_id, score_eligible, blood_eligible, user_id)
    let mut solve_list: Vec<EligibleSolve> = Vec::new();
    for p in &parts {
        let Some(per) = solved.get(&p.id) else {
            continue;
        };
        for (cid, (t, uid)) in per {
            let Some(challenge) = meta_of.get(cid) else {
                continue;
            };
            if challenge.challenge_type.uses_ad_engine() {
                continue;
            }
            // Both the partial and full evidence sets were cut at the freeze.
            let within_window = *t >= g.start_time_utc && *t < g.end_time_utc;
            let within_deadline = challenge.deadline_utc.is_none_or(|d| *t <= d);
            let within_valid = within_window && within_deadline;
            let perm = perm_of(p.division_id, *cid);
            let score_eligible = within_valid && perm.contains(GamePermission::GET_SCORE);
            let affect_dynamic =
                within_valid && perm.contains(GamePermission::AFFECT_DYNAMIC_SCORE);
            let flags = progress.get(&(p.id, *cid)).map(|s| s.progress);
            let complete = flags.is_none_or(|flags| flags.is_complete());
            let blood_eligible =
                within_valid && complete && perm.contains(GamePermission::GET_BLOOD);
            if affect_dynamic {
                let (completed, required) =
                    flags.map_or((1, 1), |flags| (flags.completed(), flags.required()));
                *effective_numerators
                    .entry(*cid)
                    .or_default()
                    .entry(required)
                    .or_default() += u64::from(completed);
                if complete {
                    *accepted_count.entry(*cid).or_insert(0) += 1;
                }
            }
            solve_list.push((*t, p.id, *cid, score_eligible, blood_eligible, *uid));
        }
    }

    // Sum equal-denominator numerators first, in deterministic denominator order.
    let effective_count: HashMap<i32, f64> = effective_numerators
        .into_iter()
        .map(|(id, counts)| {
            (
                id,
                counts
                    .into_iter()
                    .map(|(required, completed)| completed as f64 / f64::from(required))
                    .sum(),
            )
        })
        .collect();
    // Current (dynamic) score per challenge. A&D / KotH are live-scored — 0 here,
    // matching RSCTF `GenScoreboard`.
    let mut current_score: HashMap<i32, i32> = HashMap::new();
    for c in &challenges {
        let score = if matches!(
            c.challenge_type,
            ChallengeType::AttackDefense | ChallengeType::KingOfTheHill
        ) {
            0
        } else {
            calculate_fractional_challenge_score(
                c.original_score,
                c.min_score_rate,
                c.difficulty,
                effective_count.get(&c.id).copied().unwrap_or(0.0),
                c.score_curve,
            )
        };
        current_score.insert(c.id, score);
    }

    // Packed blood-bonus bits -> per-tier multiplicative factor (`bits/1000 + 1`),
    // computed in `f32` like RSCTF (`int * float` then banker's round).
    let bonus = g.blood_bonus_value;

    // Assign blood tiers + per-solve contributions in submit-time order.
    solve_list.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut per_part_items: HashMap<i32, Vec<ChallengeItem>> = HashMap::new();
    let mut timeline_steps: HashMap<i32, Vec<(DateTime<Utc>, i32)>> = HashMap::new();
    // Last SCORE-ELIGIBLE solve time per participation (RSCTF only advances
    // LastSubmissionTime for scoring solves, so ineligible late solves can't push a
    // team above one with earlier eligible solves). Solves are iterated in ascending
    // time order, so the final insert wins.
    let mut last_solve: HashMap<i32, DateTime<Utc>> = HashMap::new();
    let winners = crate::services::first_blood::solve_winners(
        st.pg(),
        crate::services::static_flags::GameId(game_id),
        cutoff,
    )
    .await?;
    let mut blood_count: HashMap<i32, usize> = HashMap::new();
    let mut challenge_bloods: HashMap<i32, Vec<Blood>> = HashMap::new();
    for (time, part_id, chal_id, score_eligible, blood_eligible, user_id) in &solve_list {
        let score = current_score.get(chal_id).copied().unwrap_or(0);
        let disable_blood = meta_of.get(chal_id).is_some_and(|c| c.disable_blood_bonus);
        let snapshot = progress.get(&(*part_id, *chal_id));
        let flags = snapshot.map(|s| s.progress);
        let mut sub_type = if flags.is_some_and(|flags| !flags.is_complete()) {
            SubmissionType::Partial
        } else {
            SubmissionType::Normal
        };
        // Bloods: a team that cannot score (score_eligible) must not consume a
        // first/second/third-blood SLOT, which would downgrade the tier of every
        // legitimately-scoring solver after it (RSCTF gates blood on BloodEligible
        // && ScoreEligible).
        if *blood_eligible && *score_eligible {
            // The first committed claim owns tier one even if a competing
            // transaction started earlier. Preserve chronological timelines.
            let winner = winners.get(chal_id);
            let tier = if winner == Some(part_id) {
                0
            } else {
                let count = blood_count
                    .entry(*chal_id)
                    .or_insert(usize::from(winner.is_some()));
                let tier = *count;
                *count += 1;
                tier
            };
            if tier < 3 {
                sub_type = match tier {
                    0 => SubmissionType::FirstBlood,
                    1 => SubmissionType::SecondBlood,
                    _ => SubmissionType::ThirdBlood,
                };
                if let Some(team_id) = part_team.get(part_id) {
                    let badges = challenge_bloods.entry(*chal_id).or_default();
                    badges.insert(
                        tier.min(badges.len()),
                        Blood {
                            id: *team_id,
                            name: team_names.get(team_id).cloned().unwrap_or_default(),
                            avatar: team_avatars.get(team_id).cloned().flatten(),
                            submit_time_utc: Some(*time),
                        },
                    );
                }
            }
        }
        // Blood classification and the scoreboard badge are independent of the
        // optional point multiplier. Disabling the bonus keeps the tier but uses
        // the base score, matching the organizer-facing setting's meaning.
        let held = part_team
            .get(part_id)
            .and_then(|team| crate::services::challenge_scoring::held(&policies, *chal_id, *team));
        let contribution = if !*score_eligible {
            0
        } else if let Some(points) = held {
            points.settled as i32
        } else {
            solve_contribution(
                flags.map_or(score, |flags| flags.points(score)),
                bonus,
                sub_type,
                disable_blood,
            )
        };
        if let Some(team) = part_team.get(part_id) {
            let events = timeline_steps.entry(*team).or_default();
            if let Some(snapshot) = snapshot {
                let mut previous = 0;
                for (index, (at, earned)) in snapshot.steps.iter().enumerate() {
                    let value = if index + 1 == snapshot.steps.len() {
                        contribution
                    } else if *score_eligible && held.is_none() {
                        earned.points(score)
                    } else {
                        0
                    };
                    events.push((*at, value - previous));
                    previous = value;
                }
            } else {
                events.push((*time, contribution));
            }
        }
        // Every solve is listed in the team's cells (score 0 when ineligible), but only
        // score-eligible solves advance the tie-break last-submission time.
        if *score_eligible {
            last_solve.insert(*part_id, *time);
        }
        per_part_items
            .entry(*part_id)
            .or_default()
            .push(ChallengeItem {
                flag_progress: flags,
                id: *chal_id,
                score: contribution,
                submission_type: sub_type,
                user_name: user_id.and_then(|u| user_names.get(&u).cloned()),
                time: *time,
            });
    }

    // Backfill the challenge column map: dynamic score, live solve count, bloods.
    for infos in challenges_map.values_mut() {
        for info in infos.iter_mut() {
            info.score = current_score.get(&info.id).copied().unwrap_or(info.score);
            info.solved = accepted_count.get(&info.id).copied().unwrap_or(0);
            if let Some(bloods) = challenge_bloods.remove(&info.id) {
                info.bloods = bloods;
            }
        }
    }

    let mut items: Vec<(ScoreboardItem, DateTime<Utc>)> = parts
        .iter()
        .map(|p| {
            // Already time-ordered: solves were pushed in the global sort order.
            let solved_challenges = per_part_items.remove(&p.id).unwrap_or_default();
            let score: i64 = solved_challenges.iter().map(|c| c.score as i64).sum();
            let last = last_solve
                .get(&p.id)
                .copied()
                .unwrap_or(DateTime::<Utc>::MIN_UTC);
            (
                ScoreboardItem {
                    id: p.team_id,
                    name: team_names.get(&p.team_id).cloned().unwrap_or_default(),
                    bio: None,
                    division_id: p.division_id,
                    avatar: team_avatars.get(&p.team_id).cloned().flatten(),
                    score,
                    rank: 0,
                    division_rank: None,
                    last_submission_time: last,
                    solved_count: solved_challenges
                        .iter()
                        .filter(|c| c.submission_type != SubmissionType::Partial)
                        .count(),
                    solved_challenges,
                },
                last,
            )
        })
        .collect();

    // Rank: score desc, then earlier last-solve first, then stable team id. The
    // final key makes exact ties deterministic across database query plans.
    items.sort_by(compare_scoreboard_rows);

    // Rank (1-based, overall) plus per-division rank: teams are iterated in the same
    // overall order, and DivisionRank is a running 1-based counter per divisionId
    // (RSCTF `GenScoreboard`).
    let mut overall_count = 0;
    let mut division_counts: HashMap<i32, i32> = HashMap::new();
    let ranked: Vec<ScoreboardItem> = items
        .into_iter()
        .map(|(mut item, _)| {
            let valid_division = item
                .division_id
                .and_then(|div_id| default_perms.get(&div_id).map(|p| (div_id, *p)));
            if may_rank_overall(item.division_id, &default_perms) {
                overall_count += 1;
                item.rank = overall_count;
            }
            if let Some((div_id, _)) = valid_division {
                let rank = division_counts.entry(div_id).or_insert(0);
                *rank += 1;
                item.division_rank = Some(*rank);
            }
            item
        })
        .collect();

    // Timelines: cumulative-score series for the top-10 overall (keyed 0) and the
    // top-10 of each division, as a list of RSCTF `TimeLineItem { divisionId, teams }`.
    // The overall entry is always emitted (the client field is required).
    let mut overall: Vec<Json> = Vec::new();
    let mut by_div: BTreeMap<i32, Vec<Json>> = BTreeMap::new();
    for item in &ranked {
        if (1..=10).contains(&item.rank) {
            overall.push(build_timeline_series(item, timeline_steps.get(&item.id)));
        }
        if let (Some(div_id), Some(drank)) = (item.division_id, item.division_rank) {
            if drank <= 10 {
                by_div
                    .entry(div_id)
                    .or_default()
                    .push(build_timeline_series(item, timeline_steps.get(&item.id)));
            }
        }
    }
    let mut timelines: Vec<Json> = vec![serde_json::json!({ "divisionId": 0, "teams": overall })];
    for (div_id, teams) in by_div {
        timelines.push(serde_json::json!({ "divisionId": div_id, "teams": teams }));
    }

    Ok(ScoreboardModel {
        update_time_utc: Utc::now(),
        blood_bonus: g.blood_bonus_value,
        timelines,
        items: ranked,
        divisions: divisions_json,
        challenges: challenges_map,
        challenge_count,
        freeze: g.freeze_time_utc,
        is_frozen_view,
    })
}

#[cfg(test)]
#[path = "scoreboard_wire_tests.rs"]
mod scoreboard_wire_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;

    fn row(id: i32, score: i64, last: DateTime<Utc>) -> (ScoreboardItem, DateTime<Utc>) {
        (
            ScoreboardItem {
                id,
                name: id.to_string(),
                bio: None,
                division_id: None,
                avatar: None,
                score,
                rank: 0,
                division_rank: None,
                last_submission_time: last,
                solved_challenges: Vec::new(),
                solved_count: 0,
            },
            last,
        )
    }

    #[test]
    fn exact_ties_use_team_id_as_the_stable_final_key() {
        let last = DateTime::<Utc>::MIN_UTC;
        let mut rows = vec![row(9, 100, last), row(2, 100, last), row(5, 100, last)];
        rows.sort_by(compare_scoreboard_rows);
        assert_eq!(
            rows.into_iter().map(|r| r.0.id).collect::<Vec<_>>(),
            [2, 5, 9]
        );
    }

    #[test]
    fn overall_rank_is_default_division_permission_and_fails_closed() {
        let defaults = HashMap::from([
            (1, GamePermission::RANK_OVERALL),
            (2, GamePermission::GET_SCORE),
        ]);
        assert!(may_rank_overall(None, &defaults));
        assert!(may_rank_overall(Some(1), &defaults));
        assert!(!may_rank_overall(Some(2), &defaults));
        assert!(!may_rank_overall(Some(404), &defaults));
    }

    #[test]
    fn score_formula_defensively_bounds_legacy_bad_metadata() {
        assert_eq!(
            calculate_challenge_score(-100, -1.0, 0.0, 10, ScoreCurve::Linear),
            0
        );
        let score =
            calculate_challenge_score(100, f64::NAN, f64::INFINITY, 10, ScoreCurve::Standard);
        assert!((0..=100).contains(&score));
    }

    #[test]
    fn attainable_jeopardy_ceiling_reserves_largest_blood_bonus() {
        let bonus = (500_i64 << 20) | (250_i64 << 10) | 100_i64;
        assert_eq!(maximum_jeopardy_contribution(100, bonus, true), 150);
        assert_eq!(maximum_jeopardy_contribution(100, bonus, false), 100);
        assert_eq!(maximum_jeopardy_contribution(-100, bonus, true), 0);
    }

    #[test]
    fn blood_tiers_inherit_event_rates_unless_disabled() {
        let bonus = (50_i64 << 20) | (30 << 10) | 10;
        for (tier, points) in [
            (SubmissionType::FirstBlood, 105),
            (SubmissionType::SecondBlood, 103),
            (SubmissionType::ThirdBlood, 101),
        ] {
            assert_eq!(solve_contribution(100, 0, tier, false), 100);
            assert_eq!(solve_contribution(100, bonus, tier, false), points);
            assert_eq!(solve_contribution(100, bonus, tier, true), 100);
        }
    }

    #[test]
    fn game_row_invalidation_fences_an_inflight_generation() {
        let game_id = i32::MIN;
        let before = game_row_cache_generation(game_id);
        invalidate_game_row_cache(game_id);
        assert_ne!(game_row_cache_generation(game_id), before);
    }

    #[test]
    fn participant_index_projects_one_team_without_rescanning_the_board() {
        let first = row(7, 120, DateTime::<Utc>::MIN_UTC).0;
        let second = row(9, 80, DateTime::<Utc>::MIN_UTC).0;
        let board = ScoreboardModel {
            update_time_utc: DateTime::<Utc>::MIN_UTC,
            blood_bonus: 0,
            timelines: Vec::new(),
            items: vec![first, second],
            divisions: Vec::new(),
            challenges: BTreeMap::new(),
            challenge_count: 0,
            freeze: None,
            is_frozen_view: false,
        };

        let index = participant_index_from_board(&board);
        assert_eq!(index.items.len(), 2);
        assert_eq!(index.items.get(&9).map(|item| item.score), Some(80));
        assert!(index.items.get(&404).is_none());
    }

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn canonical_first_solve_query_ignores_history_outside_the_event_window() {
        let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
            .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
        let mut connection = sqlx::PgConnection::connect(&database_url).await.unwrap();
        sqlx::raw_sql(
            r#"CREATE TEMP TABLE "Games" (
                 id INTEGER PRIMARY KEY, practice_mode BOOLEAN NOT NULL,
                 start_time_utc TIMESTAMPTZ NOT NULL, end_time_utc TIMESTAMPTZ NOT NULL
               );
               CREATE TEMP TABLE "GameChallenges" (
                 id INTEGER PRIMARY KEY, game_id INTEGER,
                 is_enabled BOOLEAN, review_status SMALLINT, flag_solve_mode SMALLINT DEFAULT 0
               );
               CREATE TEMP TABLE "Submissions" (
                 id INTEGER PRIMARY KEY, participation_id INTEGER,
                 challenge_id INTEGER, game_id INTEGER, status SMALLINT,
                 submit_time_utc TIMESTAMPTZ, user_id UUID
               );
               CREATE TEMP TABLE "FirstSolves" (
                 participation_id INTEGER, challenge_id INTEGER,
                 submission_id INTEGER
               );
               INSERT INTO "Games" VALUES (
                 7, TRUE, '2026-01-01T00:00:00Z', '2026-01-01T01:00:00Z'
               );
               INSERT INTO "GameChallenges" VALUES (9, 7, TRUE, 0, 0);
               INSERT INTO "Submissions" VALUES
                 (101, 11, 9, 7, 1, '2026-01-01T00:00:00Z', NULL),
                 (102, 11, 9, 7, 1, '2026-01-01T00:01:00Z', NULL),
                 (103, 12, 9, 7, 1, '2025-12-31T23:59:59.999Z', NULL),
                 (104, 13, 9, 7, 1, '2026-01-01T01:00:00Z', NULL),
                 (105, 14, 9, 7, 1, '2026-01-01T01:00:00.001Z', NULL);
               INSERT INTO "FirstSolves" VALUES
                 (11, 9, 101), (12, 9, 103), (13, 9, 104), (14, 9, 105);"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();

        let rows = sqlx::query_as::<_, (i32, i32, DateTime<Utc>, Option<Uuid>)>(
            FIRST_SOLVE_SCOREBOARD_SQL,
        )
        .bind(7)
        .bind(AnswerResult::Accepted as i16)
        .bind(ChallengeReviewStatus::Active as i16)
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].0, rows[0].1), (11, 9));
        assert_eq!(
            rows[0].2,
            "2026-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap()
        );
    }
}
