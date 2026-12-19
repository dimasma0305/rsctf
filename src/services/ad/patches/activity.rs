//! Delayed deployment activity and organizer-controlled ZIP publications.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::services::ad::desired_state::{decide_desired_state, DesiredStateDecision};
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::enums::ParticipationStatus;
use crate::utils::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

pub(crate) struct GameId(pub i32);
pub(crate) struct ChallengeId(pub i32);
pub(crate) struct RevisionId(pub i32, pub i32);

/// Report the organizer policy for this team service and revision.
pub(crate) async fn publication_terms(
    db: &mut PgConnection,
    who: LiveParticipationIdentity<'_>,
    revision: RevisionId,
) -> AppResult<Option<(i32, String)>> {
    Ok(sqlx::query_as(
        r#"SELECT p.team_delay_ticks,r.commit_id FROM "AdPatchRevisions" r
        JOIN "AdTeamServices" s ON s.id=r.service_id
        JOIN "AdPatchActivityPolicies" p ON p.game_id=s.game_id AND p.enabled
        JOIN "AdPatchStarters" a ON a.challenge_id=s.challenge_id AND a.zip_patch_enabled
        WHERE r.service_id=$1 AND r.revision=$2 AND s.participation_id=$3
          AND s.game_id=$4 AND p.team_delay_ticks IS NOT NULL
          AND a.share_deployed_zips AND (a.allow_starter_download OR a.starter_download_after_unlock)"#,
    )
    .bind(revision.0)
    .bind(revision.1)
    .bind(who.participation_id)
    .bind(who.game_id)
    .fetch_optional(db)
    .await?)
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PolicyState {
    #[serde(skip_serializing_if = "Option::is_none")]
    team_delay_ticks: Option<i32>,
    enabled: bool,
    revision: i64,
    editable: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    can_enable_live: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Update {
    team_delay_ticks: Option<i32>,
    enabled: bool,
    expected_revision: i64,
    #[serde(default)]
    enable_live: bool,
}

const POLICY: &str = r#"SELECT p.team_delay_ticks, COALESCE(p.enabled,false) enabled, COALESCE(p.revision,0) revision,
    g.start_time_utc > clock_timestamp() AND NOT EXISTS
      (SELECT 1 FROM "AdRounds" r WHERE r.game_id=g.id) editable,
    $2::boolean AND NOT COALESCE(p.enabled,false)
      AND g.start_time_utc<=clock_timestamp() AND g.end_time_utc>clock_timestamp()
      AND EXISTS(SELECT 1 FROM "GameChallenges" c JOIN "AdPatchStarters" s ON s.challenge_id=c.id
        WHERE c.game_id=g.id AND c."Type"=4 AND NOT c.ad_self_hosted AND s.zip_patch_enabled
          AND c.is_enabled AND NOT c.deletion_pending AND c.review_status=0) can_enable_live
    FROM "Games" g LEFT JOIN "AdPatchActivityPolicies" p ON p.game_id=g.id
    WHERE g.id=$1 AND NOT g.deletion_pending"#;

pub(crate) async fn policy(
    pool: &PgPool,
    game: GameId,
    user: &CurrentUser,
) -> AppResult<PolicyState> {
    sqlx::query_as(POLICY)
        .bind(game.0)
        .bind(user.is_admin())
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| AppError::not_found("Game not found"))
}

pub(crate) async fn update(
    pool: &PgPool,
    user: &CurrentUser,
    game: GameId,
    change: Update,
) -> AppResult<PolicyState> {
    if change.enable_live
        && (!user.is_admin() || !change.enabled || change.team_delay_ticks != Some(10))
    {
        return Err(AppError::Forbidden);
    }
    if change
        .team_delay_ticks
        .is_some_and(|ticks| !change.enabled || !(1..=10_000).contains(&ticks))
    {
        return Err(AppError::bad_request(
            "Enable patch activity and choose a delay of 1 to 10000 ticks",
        ));
    }
    let mut tx = crate::utils::database::begin_sqlx_transaction(pool).await?;
    if !user.is_admin()
        && sqlx::query_scalar::<_, i32>(
            r#"SELECT game_id FROM "GameManagers" WHERE game_id=$1 AND user_id=$2 FOR SHARE"#,
        )
        .bind(game.0)
        .bind(user.id)
        .fetch_optional(&mut *tx)
        .await?
        .is_none()
    {
        return Err(AppError::Forbidden);
    }
    sqlx::query_scalar::<_, i32>(
        r#"SELECT id FROM "Games" WHERE id=$1 AND NOT deletion_pending FOR UPDATE"#,
    )
    .bind(game.0)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::not_found("Game not found"))?;
    let mut policy: PolicyState = sqlx::query_as(POLICY)
        .bind(game.0)
        .bind(user.is_admin())
        .fetch_one(&mut *tx)
        .await?;
    if let DesiredStateDecision::Transition { next_revision } = decide_desired_state(
        (policy.enabled, policy.team_delay_ticks),
        policy.revision,
        (change.enabled, change.team_delay_ticks),
        change.expected_revision,
        "Patch activity",
    )? {
        let allowed = if change.enable_live {
            policy.can_enable_live
        } else {
            policy.editable
        };
        if !allowed {
            return Err(AppError::conflict(
                "Choose patch visibility before the game starts",
            ));
        }
        sqlx::query(
            r#"INSERT INTO "AdPatchActivityPolicies"(game_id,enabled,revision,team_delay_ticks,live_only,changed_at)
               VALUES($1,$2,$3,$4,$5,clock_timestamp()) ON CONFLICT(game_id) DO UPDATE
               SET team_delay_ticks=EXCLUDED.team_delay_ticks, enabled=EXCLUDED.enabled,
                   revision=EXCLUDED.revision, changed_at=EXCLUDED.changed_at, live_only=EXCLUDED.live_only"#,
        )
        .bind(game.0)
        .bind(change.enabled)
        .bind(next_revision)
        .bind(change.team_delay_ticks)
        .bind(change.enable_live)
        .execute(&mut *tx)
        .await?;
        policy.enabled = change.enabled;
        policy.team_delay_ticks = change.team_delay_ticks;
        policy.revision = next_revision;
        policy.can_enable_live = false;
    }
    tx.commit().await?;
    Ok(policy)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ActivityQuery {
    #[serde(default)]
    teams: bool,
    after_tick: Option<i32>,
    after_team: Option<i32>,
    #[serde(default)]
    zip_only: bool,
    #[serde(default)]
    search: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct RoundActivity {
    round: i32,
    deployments: i64,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Deployment {
    #[serde(skip)]
    team_id: i32,
    team_name: String,
    tick: i32,
    deployments: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    zips: Option<Vec<uuid::Uuid>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cursor {
    after_tick: i32,
    after_team: i32,
}

#[derive(Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub(crate) enum Activity {
    Anonymous(Vec<RoundActivity>),
    Teams {
        challenge: String,
        share_deployed_zips: bool,
        delay_ticks: i32,
        items: Vec<Deployment>,
        next: Option<Cursor>,
    },
}

#[derive(PartialEq, sqlx::FromRow)]
pub(crate) struct PublishedSource {
    pub service_id: i32,
    pub revision: i32,
    pub commit_id: String,
}

// Both the listing and the download (including its final access check) use
// the same eligible rounds, accepted teams and division filter.
macro_rules! visible_deployments {
    ($projection:literal, $filter:literal) => {
        concat!(
            r#"WITH eligible AS (
                SELECT number,start_time_utc,end_time_utc FROM "AdRounds"
                WHERE game_id=$1 AND finalized AND end_time_utc > $3 AND end_time_utc <= statement_timestamp()
                ORDER BY number DESC OFFSET $4
            ) SELECT "#, $projection, r#"
            FROM eligible r
            JOIN "AdTeamPatchDeployments" d ON d.finished_at >= r.start_time_utc AND d.finished_at < r.end_time_utc
            JOIN "AdTeamServices" s ON s.id=d.service_id AND s.game_id=$1 AND s.challenge_id=$2
            JOIN "Participations" p ON p.id=s.participation_id AND p.game_id=s.game_id
            JOIN "Participations" viewer ON viewer.id=$5 AND viewer.game_id=s.game_id
            JOIN "Teams" t ON t.id=p.team_id AND NOT t.deletion_pending
            JOIN "AdPatchStarters" a ON a.challenge_id=s.challenge_id AND a.zip_patch_enabled
            LEFT JOIN "AdPublishedPatchZips" z ON z.job_id=d.job_id AND z.service_id=s.id
              AND z.delay_ticks=$4 AND a.share_deployed_zips
              AND (a.allow_starter_download OR a.starter_download_after_unlock)
            WHERE p.status=$6 AND p.team_id<>viewer.team_id AND d.finished_at >= $3
              AND p.division_id IS NOT DISTINCT FROM viewer.division_id "#, $filter
        )
    };
}

async fn visibility(
    db: &mut PgConnection,
    game: GameId,
) -> AppResult<Option<(chrono::DateTime<chrono::Utc>, Option<i32>)>> {
    Ok(sqlx::query_as(
        r#"SELECT changed_at,team_delay_ticks FROM "AdPatchActivityPolicies" WHERE game_id=$1 AND enabled FOR SHARE"#,
    ).bind(game.0).fetch_optional(db).await?)
}

pub(crate) async fn published_source(
    db: &mut PgConnection,
    who: LiveParticipationIdentity<'_>,
    challenge: ChallengeId,
    id: uuid::Uuid,
) -> AppResult<PublishedSource> {
    let unavailable = || AppError::not_found("Published ZIP unavailable");
    let Some((since, Some(delay))) = visibility(db, GameId(who.game_id)).await? else {
        return Err(unavailable());
    };
    sqlx::query_as(visible_deployments!(
        "z.service_id,z.revision,z.commit_id",
        "AND z.id=$7 LIMIT 1"
    ))
    .bind(who.game_id)
    .bind(challenge.0)
    .bind(since)
    .bind(delay)
    .bind(who.participation_id)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(unavailable)
}

pub(crate) async fn list(
    db: &mut PgConnection,
    who: LiveParticipationIdentity<'_>,
    challenge: ChallengeId,
    page: ActivityQuery,
) -> AppResult<Option<Activity>> {
    let (tick, team) = match (page.after_tick, page.after_team) {
        (None, None) => (i32::MAX, 0),
        (Some(tick), Some(team)) if page.teams && tick > 0 && team > 0 => (tick, team),
        _ => return Err(AppError::bad_request("Invalid activity cursor")),
    };
    let search = page.search.trim();
    if search.chars().count() > 100 || search.contains('\0') {
        return Err(AppError::bad_request("Invalid ZIP search"));
    }
    let Some((since, delay)) = visibility(db, GameId(who.game_id)).await? else {
        return Ok(None);
    };

    // Legacy clients receive the same array, subject to the configured delay.
    let Some(delay_ticks) = delay.filter(|_| page.teams) else {
        let rows = sqlx::query_as::<_,RoundActivity>(r#"
            SELECT r.number AS round,
                (SELECT COUNT(*) FROM "ControlPlaneJobs" j
                 WHERE j.game_id=$1 AND j.challenge_id=$2 AND j.kind='AdActivate' AND j.status=2
                   AND j.result @> '{"reset":true}'::jsonb
                   AND j.created_at_utc >= $3 AND j.finished_at_utc >= r.start_time_utc
                   AND j.finished_at_utc < r.end_time_utc) AS deployments
            FROM (SELECT number,start_time_utc,end_time_utc FROM "AdRounds"
                  WHERE game_id=$1 AND finalized AND start_time_utc >= $3 AND end_time_utc <= statement_timestamp()
                  ORDER BY number DESC LIMIT 12 OFFSET $4) r
            ORDER BY r.number DESC"#)
            .bind(who.game_id).bind(challenge.0).bind(since).bind(delay.unwrap_or(1)).fetch_all(db).await?;
        return Ok(Some(Activity::Anonymous(rows)));
    };
    let (title, share_deployed_zips) = sqlx::query_as::<_, (String, bool)>(
        r#"SELECT c.title, a.share_deployed_zips AND (a.allow_starter_download OR a.starter_download_after_unlock)
           FROM "GameChallenges" c JOIN "AdPatchStarters" a ON a.challenge_id=c.id
           WHERE c.game_id=$1 AND c.id=$2 FOR SHARE OF a"#,
    )
    .bind(who.game_id)
    .bind(challenge.0)
    .fetch_one(&mut *db)
    .await?;
    // Apply the delay before the cursor. Only finalized, elapsed rounds count,
    // even if numbering skips or a pause lasts longer than the whole delay.
    let mut items = sqlx::query_as::<_, Deployment>(visible_deployments!(
        "t.id AS team_id,t.name AS team_name,r.number AS tick,COUNT(*) AS deployments,
         (array_agg(z.id ORDER BY d.finished_at DESC,z.id) FILTER (WHERE z.id IS NOT NULL))[1:20] AS zips",
        "AND (r.number<$7 OR (r.number=$7 AND t.id>$8))
        AND (NOT $9 OR z.id IS NOT NULL)
        AND ($10='' OR strpos(lower(t.name),lower($10))>0 OR r.number::text=$10)
        GROUP BY r.number,t.id,t.name ORDER BY r.number DESC,t.id LIMIT 21"
    ))
        .bind(who.game_id).bind(challenge.0).bind(since).bind(delay_ticks)
        .bind(who.participation_id).bind(ParticipationStatus::Accepted as i16)
        .bind(tick).bind(team).bind(page.zip_only).bind(search).fetch_all(db).await?;
    let next = if items.len() > 20 {
        items.truncate(20);
        items.last().map(|row| Cursor {
            after_tick: row.tick,
            after_team: row.team_id,
        })
    } else {
        None
    };
    Ok(Some(Activity::Teams {
        challenge: title,
        share_deployed_zips,
        delay_ticks,
        items,
        next,
    }))
}
