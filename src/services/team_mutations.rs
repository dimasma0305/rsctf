//! Team profile and membership decisions on the transaction that owns
//! the team-roster advisory lock. External effects run only after commit.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::utils::error::{AppError, AppResult};
use sqlx::PgConnection;
use uuid::Uuid;

pub(crate) mod removal;
pub(crate) mod roster_policy;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub(crate) struct TeamId(pub i32);

pub(crate) const MAX_TEAM_NAME_CHARS: usize = 128;
pub(crate) const MAX_TEAM_BIO_CHARS: usize = 4_096;

pub(crate) fn validate_team_profile(name: Option<&str>, bio: Option<&str>) -> AppResult<()> {
    if let Some(name) = name {
        let length = name.chars().count();
        if !(1..=MAX_TEAM_NAME_CHARS).contains(&length) {
            return Err(AppError::bad_request(format!(
                "Team name must be between 1 and {MAX_TEAM_NAME_CHARS} characters"
            )));
        }
    }
    if bio.is_some_and(|bio| bio.chars().count() > MAX_TEAM_BIO_CHARS) {
        return Err(AppError::bad_request(format!(
            "Team bio cannot exceed {MAX_TEAM_BIO_CHARS} characters"
        )));
    }
    Ok(())
}

/// Serialize team changes across replicas. Take the process gate and
/// admission permit before checking out a PostgreSQL connection.
pub(crate) struct RosterMutationLock {
    distributed: crate::utils::single_flight::PgAdvisoryLock,
    local: crate::utils::single_flight::CoalesceGuard,
    _admission: tokio::sync::OwnedSemaphorePermit,
}

impl RosterMutationLock {
    pub(crate) fn advisory_mut(&mut self) -> &mut crate::utils::single_flight::PgAdvisoryLock {
        &mut self.distributed
    }

    pub(crate) fn transaction_mut(&mut self) -> &mut sqlx::Transaction<'static, sqlx::Postgres> {
        self.distributed.transaction_mut()
    }

    pub(crate) async fn release(self) -> AppResult<()> {
        let Self {
            distributed,
            local,
            _admission,
        } = self;
        distributed
            .release()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        drop(local);
        drop(_admission);
        Ok(())
    }

    /// Commit the roster transaction before external teardown while retaining
    /// only the process-local gate. This releases the bounded admission permit
    /// and pooled connection; a later final cascade reacquires the distributed
    /// lock without allowing same-replica mutations to queue ahead of it.
    pub(crate) async fn release_for_external(
        self,
    ) -> AppResult<crate::utils::single_flight::CoalesceGuard> {
        let Self {
            distributed,
            local,
            _admission,
        } = self;
        distributed
            .release()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        drop(_admission);
        Ok(local)
    }
}

pub(crate) async fn acquire_roster_mutation(
    pool: &sqlx::PgPool,
    team_id: i32,
) -> AppResult<RosterMutationLock> {
    let key = format!("team-roster:{team_id}");
    let local = crate::utils::single_flight::coalesce(&key).await;
    let admission = crate::utils::single_flight::roster_access_permit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let distributed = crate::utils::single_flight::PgAdvisoryLock::acquire(pool, &key)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(RosterMutationLock {
        distributed,
        local,
        _admission: admission,
    })
}

/// Fail-fast variant for bounded player-facing profile/credential changes.
/// Same-team duplicates and aggregate admission pressure are rejected before a
/// PostgreSQL checkout, and the advisory lock itself has a short pool deadline.
pub(crate) async fn acquire_profile_mutation(
    pool: &sqlx::PgPool,
    team_id: i32,
) -> AppResult<RosterMutationLock> {
    const MESSAGE: &str = "Team profile capacity is busy; retry shortly";
    let key = format!("team-roster:{team_id}");
    let local = crate::utils::single_flight::try_coalesce(&key)
        .ok_or_else(|| AppError::overloaded(MESSAGE, 1))?;
    let admission = crate::utils::single_flight::try_roster_access_permit()
        .ok_or_else(|| AppError::overloaded(MESSAGE, 1))?;
    let distributed =
        crate::utils::single_flight::PgAdvisoryLock::try_acquire_game_control(pool, &key)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .ok_or_else(|| AppError::overloaded(MESSAGE, 1))?;
    Ok(RosterMutationLock {
        distributed,
        local,
        _admission: admission,
    })
}

/// Reject ordinary team mutations after deletion has durably started. Callers
/// hold the team-roster advisory lock in this transaction, so the check cannot
/// race the deletion fence or final cascade on another replica.
pub(crate) async fn require_team_mutable(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
) -> AppResult<()> {
    let deletion_pending: Option<bool> =
        sqlx::query_scalar(r#"SELECT deletion_pending FROM "Teams" WHERE id = $1"#)
            .bind(team_id)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    match deletion_pending {
        Some(false) => Ok(()),
        Some(true) => Err(AppError::conflict("Team is being deleted")),
        None => Err(AppError::not_found("Team not found")),
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct TeamProfileRow {
    pub(crate) id: i32,
    pub(crate) name: String,
    pub(crate) bio: Option<String>,
    pub(crate) avatar_hash: Option<String>,
    pub(crate) locked: bool,
    pub(crate) captain_id: Uuid,
    pub(crate) deletion_pending: bool,
    pub(crate) profile_revision: i64,
}

pub(crate) async fn load_profile(
    connection: &mut PgConnection,
    team_id: i32,
    lock: bool,
) -> AppResult<TeamProfileRow> {
    let sql = if lock {
        r#"SELECT id, name, bio, avatar_hash, locked, captain_id, profile_revision, deletion_pending
             FROM "Teams" WHERE id = $1 FOR UPDATE"#
    } else {
        r#"SELECT id, name, bio, avatar_hash, locked, captain_id, profile_revision, deletion_pending
             FROM "Teams" WHERE id = $1"#
    };
    sqlx::query_as(sql)
        .bind(team_id)
        .fetch_optional(connection)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .ok_or_else(|| AppError::not_found("Team not found"))
}

pub(crate) async fn lock_live_roster_account(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: Uuid,
    expected_security_stamp: &str,
) -> AppResult<()> {
    let account = sqlx::query_as::<_, (bool, i16, Option<String>)>(
        r#"SELECT email_confirmed, role, security_stamp
             FROM "AspNetUsers"
            WHERE id = $1
            FOR SHARE"#,
    )
    .bind(user_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if account.is_none_or(|(confirmed, role, stamp)| {
        !confirmed
            || role == crate::utils::enums::Role::Banned as i16
            || stamp.as_deref() != Some(expected_security_stamp)
    }) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

pub(crate) async fn is_member(db: &mut PgConnection, team: TeamId, user: Uuid) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"SELECT EXISTS (
        SELECT 1 FROM "TeamMembers" WHERE team_id=$1 AND user_id=$2
    )"#,
    )
    .bind(team.0)
    .bind(user)
    .fetch_one(db)
    .await?)
}

pub(crate) async fn has_active_game(db: &mut PgConnection, team: TeamId) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"SELECT EXISTS (
        SELECT 1 FROM "Participations" p JOIN "Games" g ON g.id=p.game_id
        WHERE p.team_id=$1 AND g.end_time_utc>clock_timestamp()
    )"#,
    )
    .bind(team.0)
    .fetch_one(db)
    .await?)
}

/// The expected revision comes from the row locked for this write. A player
/// edit also compares the client revision before reaching this step.
pub(crate) async fn write_profile(
    db: &mut PgConnection,
    current: &TeamProfileRow,
    name: &str,
    bio: Option<&str>,
    locked: bool,
) -> AppResult<TeamProfileRow> {
    let updated = sqlx::query_as::<_, TeamProfileRow>(
        r#"UPDATE "Teams" SET name=$2, bio=$3, locked=$4, profile_revision=profile_revision+1
           WHERE id=$1 AND profile_revision=$5 AND NOT deletion_pending
           RETURNING id,name,bio,avatar_hash,locked,captain_id,profile_revision,deletion_pending"#,
    )
    .bind(current.id)
    .bind(name)
    .bind(bio)
    .bind(locked)
    .bind(current.profile_revision)
    .fetch_optional(&mut *db)
    .await
    .map_err(|error| {
        if crate::utils::error::is_unique_violation(&error) {
            AppError::conflict("Team name already in use")
        } else {
            AppError::internal(error.to_string())
        }
    })?
    .ok_or_else(|| AppError::conflict("Team profile changed; reload and try again"))?;
    super::team_effects::enqueue_invalidation(db, updated.id, updated.profile_revision).await?;
    Ok(updated)
}

pub(crate) async fn admin_edit(
    pool: &sqlx::PgPool,
    team: TeamId,
    name: Option<&str>,
    bio: Option<&str>,
    locked: Option<bool>,
) -> AppResult<bool> {
    let name = name.map(str::trim);
    validate_team_profile(name, bio)?;
    let mut roster = acquire_roster_mutation(pool, team.0).await?;
    let db = roster.transaction_mut();
    let current = load_profile(db, team.0, true).await?;
    if current.deletion_pending {
        return Err(AppError::conflict("Team is being deleted"));
    }
    let name = name.unwrap_or(&current.name);
    let bio = bio.or(current.bio.as_deref());
    let locked = locked.unwrap_or(current.locked);
    let changed = (name, bio, locked)
        != (
            current.name.as_str(),
            current.bio.as_deref(),
            current.locked,
        );
    if changed {
        write_profile(db, &current, name, bio, locked).await?;
    }
    roster.release().await?;
    Ok(changed)
}
