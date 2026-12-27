//! Normalized standings across Jeopardy, Attack & Defense, and King of the Hill.
//!
//! Each format keeps its own official scoring contract. This projection maps
//! every active format onto the same fixed 0-100 interval, then weights that
//! result by the configured percentages or, by default, challenge counts.

use super::*;
use crate::models::data::OverallWeights;
use axum::http::HeaderMap;
mod bonus;
mod control;
mod recognition;
pub(crate) use bonus::{preview_zero_bonus, BonusImpact};
pub(crate) use control::{project_challenge, ChallengeProjection};

const SCORE_UNITS_PER_POINT: i64 = 10_000;
const MAX_COMPONENT_UNITS: i64 = 100 * SCORE_UNITS_PER_POINT;
const COMBINED_SCOREBOARD_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);
const COMBINED_SCOREBOARD_MIN_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(1);

static COMBINED_SCOREBOARD_SF: std::sync::LazyLock<
    crate::utils::single_flight::SingleFlight<Option<bytes::Bytes>>,
> = std::sync::LazyLock::new(crate::utils::single_flight::SingleFlight::new);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ModeChallengeCounts {
    jeopardy: i64,
    attack_defense: i64,
    koth: i64,
}

impl ModeChallengeCounts {
    fn weights(self, custom: Option<OverallWeights>) -> [i64; 3] {
        let counts = [self.jeopardy, self.attack_defense, self.koth];
        if let Some(custom) = custom {
            let shares = [custom.jeopardy, custom.attack_defense, custom.koth];
            let active = std::array::from_fn(|i| {
                if counts[i] > 0 {
                    i64::from(shares[i])
                } else {
                    0
                }
            });
            // A template can be imported before its challenges are enabled.
            if active != [0; 3] {
                return active;
            }
        }
        counts
    }

    fn from_board(board: &ScoreboardModel) -> Self {
        let mut counts = Self::default();
        for challenge in board.challenges.values().flatten() {
            match challenge.challenge_type {
                ChallengeType::AttackDefense => counts.attack_defense += 1,
                ChallengeType::KingOfTheHill => counts.koth += 1,
                _ => counts.jeopardy += 1,
            }
        }
        counts
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedMode {
    pub active: bool,
    /// Locked number of enabled, approved challenges in this format.
    pub challenge_count: i64,
    /// Effective share of the combined score, in `[0,1]`.
    pub weight: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedModes {
    pub jeopardy: CombinedMode,
    pub attack_defense: CombinedMode,
    pub koth: CombinedMode,
}

impl CombinedModes {
    fn new(counts: ModeChallengeCounts, weights: [i64; 3]) -> Self {
        let total = weights.iter().sum::<i64>();
        let mode = |challenge_count, weight: i64| CombinedMode {
            active: challenge_count > 0,
            challenge_count,
            weight: if total == 0 {
                0.0
            } else {
                weight as f64 / total as f64
            },
        };
        Self {
            jeopardy: mode(counts.jeopardy, weights[0]),
            attack_defense: mode(counts.attack_defense, weights[1]),
            koth: mode(counts.koth, weights[2]),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedScoreComponent {
    pub active: bool,
    /// Official normalized score. A&D and KotH use finalized epochs.
    pub score: f64,
    /// Live projection, equal to `score` for Jeopardy.
    pub projected_score: f64,
    /// Raw Jeopardy points earned. Absent for epoch-scored formats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub earned_points: Option<i64>,
    /// Maximum current Jeopardy contribution allowed for this division.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attainable_points: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedScoreComponents {
    pub jeopardy: CombinedScoreComponent,
    pub attack_defense: CombinedScoreComponent,
    pub koth: CombinedScoreComponent,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedScoreboardItem {
    pub first_bloods: usize,
    pub id: i32,
    pub name: String,
    pub avatar: Option<String>,
    pub division_id: Option<i32>,
    pub division: Option<String>,
    pub rank: i32,
    pub division_rank: Option<i32>,
    /// Weighted mean of official component scores.
    pub score: f64,
    /// Weighted mean including open A&D/KotH epochs.
    pub projected_score: f64,
    pub components: CombinedScoreComponents,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedDivision {
    pub id: i32,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedScoreboardModel {
    pub individual_first_bloods: Vec<recognition::Player>,
    #[serde(with = "crate::utils::datetime::millis")]
    pub generated_at: DateTime<Utc>,
    #[serde(with = "crate::utils::datetime::millis_opt")]
    pub freeze: Option<DateTime<Utc>>,
    pub is_frozen_view: bool,
    /// True when every active epoch-scored format has durably settled.
    pub fully_settled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overall_weights: Option<OverallWeights>,
    pub modes: CombinedModes,
    pub divisions: Vec<CombinedDivision>,
    pub items: Vec<CombinedScoreboardItem>,
}

#[derive(Debug)]
struct DivisionAccess {
    name: String,
    default_permissions: i32,
    challenge_permissions: HashMap<i32, i32>,
}

#[derive(Debug, sqlx::FromRow)]
struct DivisionAccessRow {
    id: i32,
    name: String,
    default_permissions: i32,
    challenge_id: Option<i32>,
    permissions: Option<i32>,
}

#[derive(Debug)]
struct RankableItem {
    model: CombinedScoreboardItem,
    score_units: i64,
    overall_eligible: bool,
    division_eligible: bool,
}

pub(crate) use crate::services::scoreboard_invalidation::combined_cache_key;

/// Do not let this derived cache add another full five seconds on top of an
/// already-aged component snapshot. A one-second floor retains single-flight
/// protection while a stale A&D SWR entry is being repaired.
fn combined_cache_ttl(generated_at: DateTime<Utc>, now: DateTime<Utc>) -> std::time::Duration {
    let age_ms = now
        .signed_duration_since(generated_at)
        .num_milliseconds()
        .max(0) as u64;
    COMBINED_SCOREBOARD_CACHE_TTL
        .saturating_sub(std::time::Duration::from_millis(age_ms))
        .max(COMBINED_SCOREBOARD_MIN_CACHE_TTL)
}

pub(crate) use crate::services::scoreboard_invalidation::invalidate_combined_scoreboard;

fn normalized_ratio_units(earned: i64, attainable: i64) -> i64 {
    if attainable <= 0 || earned <= 0 {
        return 0;
    }
    let earned = earned.min(attainable) as i128;
    let attainable = attainable as i128;
    let numerator = earned * i128::from(MAX_COMPONENT_UNITS);
    ((numerator + attainable / 2) / attainable) as i64
}

fn normalized_value_units(value: f64) -> i64 {
    if !value.is_finite() {
        return 0;
    }
    (value.clamp(0.0, 100.0) * SCORE_UNITS_PER_POINT as f64).round() as i64
}

fn score_from_units(units: i64) -> f64 {
    units as f64 / SCORE_UNITS_PER_POINT as f64
}

fn challenge_weighted_mean_units(
    values: impl Iterator<Item = (i64, i64)>,
    total_challenges: i64,
) -> i64 {
    if total_challenges <= 0 {
        return 0;
    }
    let weighted_sum: i128 = values
        .map(|(score, challenge_count)| i128::from(score) * i128::from(challenge_count))
        .sum();
    let denominator = i128::from(total_challenges);
    ((weighted_sum + denominator / 2) / denominator) as i64
}

fn permission_for(
    division_id: Option<i32>,
    challenge_id: i32,
    divisions: &HashMap<i32, DivisionAccess>,
) -> GamePermission {
    let Some(division_id) = division_id else {
        return GamePermission(GamePermission::ALL);
    };
    let Some(division) = divisions.get(&division_id) else {
        return GamePermission(0);
    };
    GamePermission(
        division
            .challenge_permissions
            .get(&challenge_id)
            .copied()
            .unwrap_or(division.default_permissions),
    )
}

async fn load_division_access(
    st: &SharedState,
    game_id: i32,
) -> AppResult<HashMap<i32, DivisionAccess>> {
    let rows = sqlx::query_as::<_, DivisionAccessRow>(
        r#"SELECT division.id, division.name, division.default_permissions,
                  config.challenge_id, config.permissions
             FROM "Divisions" AS division
        LEFT JOIN "DivisionChallengeConfigs" AS config
               ON config.division_id = division.id
            WHERE division.game_id = $1
         ORDER BY division.id, config.challenge_id"#,
    )
    .bind(game_id)
    .fetch_all(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let mut divisions = HashMap::new();
    for row in rows {
        let division = divisions.entry(row.id).or_insert_with(|| DivisionAccess {
            name: row.name,
            default_permissions: row.default_permissions,
            challenge_permissions: HashMap::new(),
        });
        if let (Some(challenge_id), Some(permissions)) = (row.challenge_id, row.permissions) {
            division
                .challenge_permissions
                .insert(challenge_id, permissions);
        }
    }
    Ok(divisions)
}

fn jeopardy_attainable_points(
    item: &ScoreboardItem,
    board: &ScoreboardModel,
    divisions: &HashMap<i32, DivisionAccess>,
) -> i64 {
    board
        .challenges
        .values()
        .flatten()
        .filter(|challenge| {
            !matches!(
                challenge.challenge_type,
                ChallengeType::AttackDefense | ChallengeType::KingOfTheHill
            )
        })
        .filter_map(|challenge| {
            let permission = permission_for(item.division_id, challenge.id, divisions);
            permission.contains(GamePermission::GET_SCORE).then(|| {
                maximum_jeopardy_contribution(
                    challenge.score,
                    board.blood_bonus,
                    permission.contains(GamePermission::GET_BLOOD)
                        && !challenge.disable_blood_bonus,
                )
            })
        })
        .map(i64::from)
        .sum()
}

fn rank_items(items: &mut [RankableItem]) {
    items.sort_by(|left, right| {
        right
            .score_units
            .cmp(&left.score_units)
            .then_with(|| left.model.id.cmp(&right.model.id))
    });

    let mut overall_position = 0;
    let mut overall_previous: Option<(i64, i32)> = None;
    let mut division_ranks: HashMap<i32, (i32, i64, i32)> = HashMap::new();
    for item in items {
        if item.overall_eligible {
            overall_position += 1;
            let rank = overall_previous.map_or(overall_position, |(score, rank)| {
                if score == item.score_units {
                    rank
                } else {
                    overall_position
                }
            });
            item.model.rank = rank;
            overall_previous = Some((item.score_units, rank));
        }
        if item.division_eligible {
            if let Some(division_id) = item.model.division_id {
                let state = division_ranks
                    .entry(division_id)
                    .or_insert((0, i64::MIN, 0));
                state.0 += 1;
                if state.1 != item.score_units {
                    state.1 = item.score_units;
                    state.2 = state.0;
                }
                item.model.division_rank = Some(state.2);
            }
        }
    }
}

fn combine_scoreboards(
    overall_weights: Option<OverallWeights>,
    freeze: Option<DateTime<Utc>>,
    jeopardy: &ScoreboardModel,
    ad: Option<&crate::services::ad::scoring::AdScoreboard>,
    koth: Option<&koth::KothScoreboardModel>,
    divisions: &HashMap<i32, DivisionAccess>,
    counts: ModeChallengeCounts,
) -> CombinedScoreboardModel {
    let weights = counts.weights(overall_weights);
    let weighted = |scores: [i64; 3]| {
        challenge_weighted_mean_units(scores.into_iter().zip(weights), weights.iter().sum())
    };
    // The combined model represents the oldest source snapshot, not the time
    // this inexpensive projection happened to serialize it.
    let generated_at = std::iter::once(jeopardy.update_time_utc)
        .chain(ad.as_ref().map(|board| board.generated_at))
        .chain(koth.as_ref().map(|board| board.generated_at))
        .min()
        .unwrap_or_else(Utc::now);
    let ad_by_team: HashMap<i32, &crate::services::ad::scoring::AdTeamScore> = ad
        .as_ref()
        .map(|board| {
            board
                .teams
                .iter()
                .map(|team| (team.team_id, team))
                .collect()
        })
        .unwrap_or_default();
    let koth_by_team: HashMap<i32, &koth::KothTeamScoreRow> = koth
        .as_ref()
        .map(|board| {
            board
                .teams
                .iter()
                .map(|team| (team.team_id, team))
                .collect()
        })
        .unwrap_or_default();

    let mut items: Vec<RankableItem> = jeopardy
        .items
        .iter()
        .map(|item| {
            let attainable = if counts.jeopardy > 0 {
                jeopardy_attainable_points(item, jeopardy, divisions)
            } else {
                0
            };
            let jeopardy_units = if counts.jeopardy > 0 {
                normalized_ratio_units(item.score, attainable)
            } else {
                0
            };
            let ad_team = ad_by_team.get(&item.id).copied();
            let ad_units = if counts.attack_defense > 0 {
                normalized_value_units(ad_team.map_or(0.0, |team| team.settled_total))
            } else {
                0
            };
            let ad_projected_units = if counts.attack_defense > 0 {
                normalized_value_units(ad_team.map_or(0.0, |team| team.projected_total))
            } else {
                0
            };
            let koth_team = koth_by_team.get(&item.id).copied();
            let koth_units = if counts.koth > 0 {
                normalized_value_units(koth_team.map_or(0.0, |team| team.settled_total))
            } else {
                0
            };
            let koth_projected_units = if counts.koth > 0 {
                normalized_value_units(koth_team.map_or(0.0, |team| team.projected_total))
            } else {
                0
            };
            let score_units = weighted([jeopardy_units, ad_units, koth_units]);
            let projected_units =
                weighted([jeopardy_units, ad_projected_units, koth_projected_units]);
            let division = item
                .division_id
                .and_then(|id| divisions.get(&id).map(|division| division.name.clone()));

            RankableItem {
                model: CombinedScoreboardItem {
                    first_bloods: 0,
                    id: item.id,
                    name: item.name.clone(),
                    avatar: item.avatar.clone(),
                    division_id: item.division_id,
                    division,
                    rank: 0,
                    division_rank: None,
                    score: score_from_units(score_units),
                    projected_score: score_from_units(projected_units),
                    components: CombinedScoreComponents {
                        jeopardy: CombinedScoreComponent {
                            active: counts.jeopardy > 0,
                            score: score_from_units(jeopardy_units),
                            projected_score: score_from_units(jeopardy_units),
                            earned_points: (counts.jeopardy > 0).then_some(item.score.max(0)),
                            attainable_points: (counts.jeopardy > 0).then_some(attainable),
                        },
                        attack_defense: CombinedScoreComponent {
                            active: counts.attack_defense > 0,
                            score: score_from_units(ad_units),
                            projected_score: score_from_units(ad_projected_units),
                            earned_points: None,
                            attainable_points: None,
                        },
                        koth: CombinedScoreComponent {
                            active: counts.koth > 0,
                            score: score_from_units(koth_units),
                            projected_score: score_from_units(koth_projected_units),
                            earned_points: None,
                            attainable_points: None,
                        },
                    },
                },
                score_units,
                overall_eligible: item.rank > 0,
                division_eligible: item.division_rank.is_some(),
            }
        })
        .collect();
    rank_items(&mut items);

    let mut division_models: Vec<CombinedDivision> = divisions
        .iter()
        .map(|(id, division)| CombinedDivision {
            id: *id,
            name: division.name.clone(),
        })
        .collect();
    division_models.sort_by_key(|division| division.id);

    let is_frozen_view = jeopardy.is_frozen_view
        || ad.as_ref().is_some_and(|board| board.is_frozen_view)
        || koth.as_ref().is_some_and(|board| board.is_frozen_view);
    let fully_settled = ad.as_ref().is_none_or(|board| board.fully_settled)
        && koth.as_ref().is_none_or(|board| board.fully_settled);

    CombinedScoreboardModel {
        individual_first_bloods: Vec::new(),
        generated_at,
        freeze,
        is_frozen_view,
        fully_settled,
        overall_weights,
        modes: CombinedModes::new(counts, weights),
        divisions: division_models,
        items: items.into_iter().map(|item| item.model).collect(),
    }
}

pub(crate) async fn build_combined_scoreboard(
    st: &SharedState,
    game: &game::Model,
    is_monitor: bool,
) -> AppResult<CombinedScoreboardModel> {
    let jeopardy = build_scoreboard_cached(st, game, is_monitor).await?;
    let project = projector(st, game, is_monitor, &jeopardy).await?;
    let mut board = project(&jeopardy);
    let cutoff = board.freeze.filter(|_| board.is_frozen_view);
    let credits = crate::services::first_blood::credits(
        st.pg(),
        crate::services::static_flags::GameId(game.id),
        cutoff,
    )
    .await?;
    recognition::apply(&mut board, &jeopardy, credits);
    Ok(board)
}

// Preview both policies against the very same division, A&D and KotH snapshots.
async fn projector<'a>(
    st: &SharedState,
    game: &'a game::Model,
    is_monitor: bool,
    jeopardy: &ScoreboardModel,
) -> AppResult<impl Fn(&ScoreboardModel) -> CombinedScoreboardModel + 'a> {
    // Eligibility and default shares use the event-wide approved challenge set.
    let counts = ModeChallengeCounts::from_board(jeopardy);
    let ad_future = async {
        if counts.attack_defense > 0 {
            ad::build_ad_scoreboard_cached(st, game.id, is_monitor)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    };
    let koth_future = async {
        if counts.koth > 0 {
            koth::build_koth_scoreboard_cached(st, game, is_monitor)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    };
    let (ad, koth, divisions) =
        tokio::try_join!(ad_future, koth_future, load_division_access(st, game.id))?;
    Ok(move |board: &ScoreboardModel| {
        combine_scoreboards(
            game.overall_weights,
            game.freeze_time_utc,
            board,
            ad.as_ref(),
            koth.as_ref(),
            &divisions,
            counts,
        )
    })
}

async fn encode_combined_scoreboard(
    model: &CombinedScoreboardModel,
) -> AppResult<super::scoreboard_encoding::BuiltBoardBody> {
    let raw = bytes::Bytes::from(
        serde_json::to_vec(model).map_err(|error| AppError::internal(error.to_string()))?,
    );
    super::scoreboard_encoding::build_bundle(raw).await
}

async fn cached_combined_scoreboard_bundle(st: &SharedState, key: &str) -> Option<bytes::Bytes> {
    let bytes = st.cache.get(key).await?;
    if super::scoreboard_encoding::valid_bundle(&bytes) {
        return Some(bytes);
    }
    tracing::warn!(
        cache_key = key,
        "evicting corrupt Overall scoreboard cache entry"
    );
    st.cache.remove(key).await;
    None
}

async fn build_combined_scoreboard_bundle(
    st: &SharedState,
    game: &game::Model,
    is_monitor: bool,
) -> AppResult<bytes::Bytes> {
    let key = combined_cache_key(game.id, is_monitor);
    if let Some(bytes) = cached_combined_scoreboard_bundle(st, &key).await {
        return Ok(bytes);
    }
    let (st2, game2, key2) = (st.clone(), game.clone(), key.clone());
    let result = COMBINED_SCOREBOARD_SF
        .run(&key, move || async move {
            if let Some(bytes) = cached_combined_scoreboard_bundle(&st2, &key2).await {
                return Some(bytes);
            }
            let model = build_combined_scoreboard(&st2, &game2, is_monitor)
                .await
                .ok()?;
            let now = Utc::now();
            let ttl = super::scoreboard_encoding::final_or_live_cache_ttl(
                !game2.practice_mode && now >= game2.end_time_utc,
                combined_cache_ttl(model.generated_at, now),
            );
            let built = encode_combined_scoreboard(&model).await.ok()?;
            if built.cacheable {
                st2.cache.set(&key2, &built.bytes, Some(ttl)).await;
            }
            Some(built.bytes)
        })
        .await;
    result.ok_or_else(|| AppError::internal("combined scoreboard cache fill failed"))
}

/// `GET /api/game/{id}/scoreboard/combined` — weighted normalized standings
/// across every active competition format in the game.
pub async fn combined_scoreboard(
    State(st): State<SharedState>,
    MaybeUser(maybe): MaybeUser,
    Path(id): Path<i32>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let game = load_game_cached(&st, id).await?;
    let is_monitor = maybe.as_ref().is_some_and(|user| user.is_monitor());
    if Utc::now() < game.start_time_utc {
        return Err(AppError::game_not_started());
    }
    let bundle = build_combined_scoreboard_bundle(&st, &game, is_monitor).await?;
    super::scoreboard_encoding::response(bundle, &headers)
}

#[cfg(test)]
mod tests;
