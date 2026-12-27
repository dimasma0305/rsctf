//! Repository scans use the same round boundary and resume checks as an editor.
//! An operator pause is never automatically resumed.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::*;
use crate::app_state::SharedState;
use crate::services::git_sync::ImportPolicy;
use crate::services::repo_binding_scheduler::RepoScanClaim;

pub(crate) async fn request(st: &SharedState, game_id: i32, policy: ImportPolicy) -> AppResult<()> {
    let ImportPolicy::BindingScan {
        owner,
        attempt,
        manual,
    } = policy
    else {
        return Err(AppError::conflict("Missing scan lease"));
    };
    let mut control = crate::services::ad_engine::acquire_ad_game_lock(&st.db, game_id).await?;
    let db = &mut **control.transaction_mut();
    let (binding, paused): (i32, bool) = sqlx::query_as(
        r#"SELECT b.id, g.ad_scoring_paused FROM "Games" g
           JOIN "RepoBindings" b ON g.repo_binding_id=b.id
           WHERE g.id=$1 AND NOT g.deletion_pending AND b.scan_lease_owner=$2
             AND b.scan_attempt=$3 AND b.scan_lease_expires_at_utc > clock_timestamp()
           FOR UPDATE OF g"#,
    )
    .bind(game_id)
    .bind(owner)
    .bind(attempt)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| AppError::conflict("Repository scan lease expired"))?;
    let active: Option<(Option<i32>, String)> = sqlx::query_as(
        r#"SELECT repository_binding_id,state FROM "CompetitionMaintenanceWindows"
           WHERE game_id=$1 AND state IN ('Requested','Editing','Applying') FOR UPDATE"#,
    )
    .bind(game_id)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((source, state)) = active {
        if state == "Editing"
            && (source == Some(binding) || (manual && source.is_none()))
            && editing_allowed(db, game_id).await?
        {
            if source.is_some() {
                sqlx::query(
                    r#"UPDATE "CompetitionMaintenanceWindows" SET actor_id=$2
                    WHERE game_id=$1 AND state='Editing' AND repository_binding_id=$3"#,
                )
                .bind(game_id)
                .bind(owner)
                .bind(binding)
                .execute(db)
                .await?;
            }
            control.release().await?;
            return Ok(());
        }
        if source != Some(binding) || state != "Requested" {
            return Err(AppError::conflict(
                "Another maintenance operation is in progress",
            ));
        }
    } else {
        if paused {
            return Err(AppError::conflict("An administrator paused scoring. Resume it or run a manual scan during maintenance."));
        }
        let created = sqlx::query(
            r#"INSERT INTO "CompetitionMaintenanceWindows"
                   (id,game_id,actor_id,state,repository_binding_id)
               SELECT $1,$2,$3,'Requested',$4
                WHERE (SELECT count(*) FROM "GameChallenges" WHERE game_id=$2 AND "Type" IN (4,5)) <= 256
                  AND (SELECT count(*) FROM "CompetitionMaintenanceWindows" WHERE game_id=$2) < 128
               ON CONFLICT DO NOTHING"#,
        ).bind(Uuid::new_v4()).bind(game_id).bind(owner).bind(binding).execute(db).await?;
        if created.rows_affected() != 1 {
            return Err(AppError::conflict(
                "Competition maintenance capacity reached",
            ));
        }
    }
    control.release().await?;
    if !enter_if_due(st, game_id).await? {
        return Err(AppError::conflict("Repository rollout is waiting for a completed round and KoTH epoch. The scan will retry automatically."));
    }
    Ok(())
}

/// Recover an interrupted application before a fresh scan, and finish an editing
/// window even when another manifest failed or the upstream became unavailable.
pub(crate) async fn finish(
    st: &SharedState,
    claim: &RepoScanClaim,
    applying_only: bool,
) -> AppResult<()> {
    let rows: Vec<(i32,Uuid)> = sqlx::query_as(
        r#"SELECT game_id, id FROM "CompetitionMaintenanceWindows"
           WHERE repository_binding_id=$1 AND (state='Applying' OR (NOT $2 AND state='Editing' AND actor_id=$3))
             AND EXISTS(SELECT 1 FROM "RepoBindings" WHERE id=$1 AND scan_lease_owner=$3
                AND scan_attempt=$4 AND scan_lease_expires_at_utc>clock_timestamp())
           ORDER BY game_id"#,
    ).bind(claim.id).bind(applying_only).bind(claim.owner).bind(claim.attempt).fetch_all(st.pg()).await?;
    for (game, window) in rows {
        resume::resume_window(st, game, window).await?;
    }
    Ok(())
}

/// A lost scan, unreachable upstream or detached binding must not pause play
/// indefinitely. The original resume fence handles retries after a crash.
pub(crate) async fn recover(st: &SharedState) -> AppResult<()> {
    let abandoned: Vec<(i32,Uuid)> = sqlx::query_as(
        r#"SELECT w.game_id,w.id FROM "CompetitionMaintenanceWindows" w
           LEFT JOIN "RepoBindings" b ON b.id=w.repository_binding_id
           WHERE w.repository_binding_id IS NOT NULL AND w.state IN ('Editing','Applying')
             AND w.entered_at < clock_timestamp()-interval '2 minutes'
             AND (b.scan_lease_expires_at_utc IS NULL OR b.scan_lease_expires_at_utc <= clock_timestamp())
           ORDER BY w.entered_at LIMIT 4"#,
    ).fetch_all(st.pg()).await?;
    for (game, id) in abandoned {
        if resume::resume_window(st, game, id).await.is_err() {
            tracing::warn!(game, "repository rollout needs maintenance attention");
        }
    }
    Ok(())
}
