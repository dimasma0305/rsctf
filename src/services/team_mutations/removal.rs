//! Membership stays intact until the network owner acknowledges revocation.
//! The short, exclusive roster transactions on either side never overlap
//! kernel reconciliation or tunnel disconnects.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{
    acquire_roster_mutation, is_member, load_profile, RosterMutationLock, TeamId, TeamProfileRow,
};
use crate::app_state::SharedState;
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::services::{ad_engine, ad_vpn};
use crate::utils::enums::ParticipationStatus;
use crate::utils::error::{AppError, AppResult};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) enum Removal {
    Leave,
    Kick(Uuid),
}

#[derive(PartialEq, Eq, sqlx::FromRow)]
struct Scope {
    game_id: i32,
    id: i32,
}

struct Claim {
    owner: Uuid,
    team: TeamId,
    scopes: Vec<Scope>,
}

/// The caller owns the same team-roster fence as the two removal phases.
/// Bundles are the only player delivery path for shared VPN and tunnel keys.
pub(crate) async fn require_bundle_available(db: &mut PgConnection, team: TeamId) -> AppResult<()> {
    if sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
           SELECT 1 FROM "TeamRemovalLeases" WHERE team_id=$1 AND expires_at_utc>clock_timestamp()
       )"#,
    )
    .bind(team.0)
    .fetch_one(db)
    .await?
    {
        return Err(AppError::overloaded(
            "Team access is being refreshed. Retry shortly.",
            2,
        ));
    }
    Ok(())
}

async fn scopes(db: &mut PgConnection, team: TeamId) -> AppResult<Vec<Scope>> {
    Ok(sqlx::query_as(
        r#"SELECT game_id,id FROM "Participations"
        WHERE team_id=$1 ORDER BY game_id,id"#,
    )
    .bind(team.0)
    .fetch_all(db)
    .await?)
}

async fn lock_games(tx: &mut Transaction<'_, Postgres>, parts: &[Scope]) -> AppResult<()> {
    let mut previous = None;
    for part in parts {
        if previous != Some(part.game_id) {
            crate::utils::single_flight::acquire_transaction_advisory_lock(
                tx,
                &ad_engine::game_lock_key(part.game_id),
            )
            .await?;
            previous = Some(part.game_id);
        }
    }
    Ok(())
}

async fn authorize(
    tx: &mut Transaction<'_, Postgres>,
    team: TeamId,
    actor: &CurrentUser,
    change: Removal,
    lock_scopes: &[Scope],
) -> AppResult<(TeamProfileRow, Uuid)> {
    let profile = load_profile(tx, team.0, false).await?;
    if profile.deletion_pending {
        return Err(AppError::conflict("Team is being deleted"));
    }
    let target = match change {
        Removal::Leave if profile.captain_id == actor.id => {
            return Err(AppError::bad_request(
                "Team captain must transfer captaincy before leaving",
            ))
        }
        Removal::Leave => actor.id,
        Removal::Kick(_) if profile.captain_id != actor.id => return Err(AppError::Forbidden),
        Removal::Kick(id) if profile.captain_id == id => {
            return Err(AppError::bad_request("Cannot kick the team captain"))
        }
        Removal::Kick(id) => id,
    };
    if !is_member(tx, team, target).await? {
        return Err(AppError::bad_request(match change {
            Removal::Leave => "You are not in this team",
            Removal::Kick(_) => "User is not in this team",
        }));
    }
    // Keep account-before-game lock ordering across join and removal.
    super::lock_live_roster_account(tx, actor.id, &actor.security_stamp).await?;
    lock_games(tx, lock_scopes).await?;
    super::roster_policy::ensure_roster_change_allowed(tx, team.0).await?;
    Ok((profile, target))
}

async fn claim(
    tx: &mut Transaction<'_, Postgres>,
    team: TeamId,
    scopes: Vec<Scope>,
) -> AppResult<Claim> {
    let owner = Uuid::new_v4();
    let claimed = sqlx::query(r#"INSERT INTO "TeamRemovalLeases"(team_id,owner_id,expires_at_utc)
          VALUES ($1,$2,clock_timestamp()+interval '90 seconds')
          ON CONFLICT(team_id) DO UPDATE SET owner_id=excluded.owner_id, expires_at_utc=excluded.expires_at_utc
          WHERE "TeamRemovalLeases".expires_at_utc<=clock_timestamp()"#)
        .bind(team.0).bind(owner).execute(&mut **tx).await?;
    if claimed.rows_affected() != 1 {
        return Err(AppError::overloaded(
            "Another roster change is in progress. Retry shortly.",
            2,
        ));
    }
    // Invalidate all outstanding bundles before closing their tunnels.
    rotate_invite(&mut **tx, team.0).await?;
    Ok(Claim {
        owner,
        team,
        scopes,
    })
}

pub(crate) async fn rotate_invite<'a>(
    db: impl sqlx::Executor<'a, Database = Postgres>,
    team_id: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"UPDATE "Teams" SET invite_token=$1, invite_revision=invite_revision+1 WHERE id=$2"#,
    )
    .bind(crate::utils::codec::random_hex(16))
    .bind(team_id)
    .execute(db)
    .await?;
    Ok(())
}

impl Claim {
    async fn consume(&self, tx: &mut Transaction<'_, Postgres>) -> AppResult<()> {
        let removed = sqlx::query(
            r#"DELETE FROM "TeamRemovalLeases"
             WHERE team_id=$1 AND owner_id=$2 AND expires_at_utc>clock_timestamp()"#,
        )
        .bind(self.team.0)
        .bind(self.owner)
        .execute(&mut **tx)
        .await?;
        if removed.rows_affected() != 1 || scopes(tx, self.team).await? != self.scopes {
            return Err(AppError::conflict(
                "Team access changed. Retry the roster change.",
            ));
        }
        Ok(())
    }

    async fn cancel(&self, pool: &PgPool) {
        // A cancelled future leaves at most one expiring row for this team.
        // A previous owner can never clear a replacement's lease.
        if sqlx::query(r#"DELETE FROM "TeamRemovalLeases" WHERE team_id=$1 AND owner_id=$2"#)
            .bind(self.team.0)
            .bind(self.owner)
            .execute(pool)
            .await
            .is_err()
        {
            tracing::warn!(team_id = self.team.0, "roster teardown claim will expire");
        }
    }
}

async fn disconnect(st: &SharedState, ids: &[i32]) -> AppResult<()> {
    let mut failed = ad_vpn::revoke_peers_for_participations(&st.db, ids)
        .await
        .is_err();
    for &id in ids {
        failed |= st.byoc.disconnect_participation(&st.db, id).await.is_err();
    }
    if failed {
        return Err(AppError::unavailable(
            "Could not refresh team connections. Retry the roster change.",
        ));
    }
    Ok(())
}

async fn revoke_keys(tx: &mut Transaction<'_, Postgres>, ids: &[i32]) -> AppResult<()> {
    if !ids.is_empty() {
        sqlx::query(r#"DELETE FROM "AdTeamApiTokens" WHERE participation_id=ANY($1)"#)
            .bind(ids)
            .execute(&mut **tx)
            .await?;
        sqlx::query(r#"DELETE FROM "AdSshKeys" WHERE participation_id=ANY($1)"#)
            .bind(ids)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Bans and team deletions already prevent new bundle issuance. Commit
/// their database revocations before invoking the network and game owners.
pub(crate) struct SuspendedTeam {
    ids: Vec<i32>,
    pub games: Vec<i32>,
}

impl SuspendedTeam {
    pub(crate) async fn prepare(
        tx: &mut Transaction<'_, Postgres>,
        team: TeamId,
    ) -> AppResult<Self> {
        let parts = scopes(tx, team).await?;
        let ids = parts.iter().map(|p| p.id).collect::<Vec<_>>();
        rotate_invite(&mut **tx, team.0).await?;
        revoke_keys(tx, &ids).await?;
        Ok(Self {
            ids,
            games: parts.iter().map(|p| p.game_id).collect(),
        })
    }

    pub(crate) async fn reconcile(&self, st: &SharedState) -> AppResult<()> {
        let network = disconnect(st, &self.ids).await;
        ad_engine::revoke_koth_capabilities(&st.db, st.cache.as_ref(), &self.ids).await?;
        network
    }
}

pub(crate) struct ReadyRemoval {
    pub roster: RosterMutationLock,
    pub profile: TeamProfileRow,
    pub games: Vec<i32>,
    pub invalidation: ad_engine::KothCapabilityCacheInvalidation,
}

/// Stage the membership removal. The caller can read its response on the
/// same transaction before committing, then apply cache invalidations.
pub(crate) async fn stage(
    st: &SharedState,
    team: TeamId,
    actor: &CurrentUser,
    change: Removal,
) -> AppResult<ReadyRemoval> {
    let mut roster = acquire_roster_mutation(st.pg(), team.0).await?;
    let tx = roster.transaction_mut();
    let parts = scopes(tx, team).await?;
    let ids = parts.iter().map(|part| part.id).collect::<Vec<_>>();
    let (profile, target) = authorize(tx, team, actor, change, &[]).await?;
    if !ids.is_empty() {
        let claim = claim(tx, team, parts).await?;
        roster.release().await?;
        let result = resume(st, actor, change, &claim, &ids).await;
        if result.is_err() {
            claim.cancel(st.pg()).await;
        }
        return result;
    }
    rotate_invite(&mut **tx, team.0).await?;
    remove_membership(tx, team.0, target).await?;
    Ok(ReadyRemoval {
        roster,
        profile,
        games: vec![],
        invalidation: Default::default(),
    })
}

async fn resume(
    st: &SharedState,
    actor: &CurrentUser,
    change: Removal,
    claim: &Claim,
    ids: &[i32],
) -> AppResult<ReadyRemoval> {
    // Bound the wait below the claim lifetime. The database deadline and
    // owner check are authoritative even after scheduling stalls.
    tokio::time::timeout(std::time::Duration::from_secs(60), disconnect(st, ids))
        .await
        .map_err(|_| {
            AppError::unavailable(
                "Team connections did not refresh in time. Retry the roster change.",
            )
        })??;
    let team = claim.team;
    let mut roster = acquire_roster_mutation(st.pg(), team.0).await?;
    let tx = roster.transaction_mut();
    claim.consume(tx).await?;
    let (profile, target) = authorize(tx, team, actor, change, &claim.scopes).await?;
    revoke_keys(tx, ids).await?;
    let invalidation =
        ad_engine::revoke_koth_capabilities_locked(tx, st.cache.as_ref(), ids).await?;
    remove_membership(tx, team.0, target).await?;
    Ok(ReadyRemoval {
        roster,
        profile,
        invalidation,
        games: claim.scopes.iter().map(|part| part.game_id).collect(),
    })
}

/// Persist the roster removal in the transaction that owns the team lock.
pub(crate) async fn remove_membership(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
    user_id: Uuid,
) -> AppResult<()> {
    // A UserParticipations row is both the live game link and the durable
    // attribution of a player to a team's scoring identity. Lock the parent
    // participations before deciding which links are mutable: an in-flight
    // evidence writer either commits first and is observed below, or waits
    // until this transaction has retained its link.
    let linked_participations: Vec<(i32, i16, bool)> = sqlx::query_as(
        r#"SELECT participation.id,
                  participation.status,
                  COALESCE(game.end_time_utc <= clock_timestamp(), FALSE) AS completed
              FROM "UserParticipations" membership
              JOIN "Participations" participation
                ON participation.id = membership.participation_id
         LEFT JOIN "Games" game ON game.id = participation.game_id
             WHERE membership.team_id = $1 AND membership.user_id = $2
             ORDER BY participation.id
             FOR UPDATE OF membership, participation"#,
    )
    .bind(team_id)
    .bind(user_id)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let mut removable_participation_ids = Vec::new();
    for (participation_id, status, completed) in linked_participations {
        let known_status = matches!(
            status,
            value if value == ParticipationStatus::Pending as i16
                || value == ParticipationStatus::Accepted as i16
                || value == ParticipationStatus::Rejected as i16
                || value == ParticipationStatus::Suspended as i16
                || value == ParticipationStatus::Unsubmitted as i16
        );
        let completed_scoring_identity = completed
            && matches!(
                status,
                value if value == ParticipationStatus::Accepted as i16
                    || value == ParticipationStatus::Suspended as i16
            );
        let owns_evidence = if completed_scoring_identity {
            false
        } else {
            crate::services::participation_evidence::has_competition_evidence(
                transaction,
                participation_id,
            )
            .await?
        };
        // Unknown legacy statuses fail closed. A completed Accepted/Suspended
        // row is the official zero-score roster identity even when it owns no
        // child evidence; removing it would permit a post-event re-registration
        // to rewrite who represented the team.
        if !completed_scoring_identity && !owns_evidence && known_status {
            removable_participation_ids.push(participation_id);
        }
    }

    sqlx::query(r#"DELETE FROM "TeamMembers" WHERE team_id = $1 AND user_id = $2"#)
        .bind(team_id)
        .bind(user_id)
        .execute(&mut **transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    // Completed Accepted/Suspended and evidence-bearing links remain as
    // immutable historical attribution. Dangling legacy links and live,
    // unscored registrations still disappear, preserving the existing
    // leave/kick revocation behavior for current game membership.
    sqlx::query(
        r#"DELETE FROM "UserParticipations" membership
            WHERE membership.team_id = $1
              AND membership.user_id = $2
              AND (
                    membership.participation_id = ANY($3)
                    OR NOT EXISTS (
                        SELECT 1 FROM "Participations" participation
                         WHERE participation.id = membership.participation_id
                    )
              )"#,
    )
    .bind(team_id)
    .bind(user_id)
    .bind(&removable_participation_ids)
    .execute(&mut **transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}
