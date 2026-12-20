//! Organizer preview ownership checks. No runtime call may run under the
//! final game-control lock.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::utils::error::{AppError, AppResult};
use sqlx::{PgConnection, Postgres, Transaction};

#[cfg(test)]
mod tests;

pub(crate) async fn confirm_removed(
    pool: &sqlx::PgPool,
    game: i32,
    challenge: i32,
) -> AppResult<()> {
    let mut tx = crate::utils::database::begin_sqlx_transaction(pool).await?;
    lock_for_finalization(&mut tx, game).await?;
    require_drained(&mut tx, game, Some(challenge)).await?;
    tx.commit().await?;
    Ok(())
}

/// Distinguish a committed preview from an unowned runtime after a lost
/// database reply. A conflicting identity must be reconciled by its owner.
pub(crate) async fn published(
    pool: &sqlx::PgPool,
    game: i32,
    challenge: i32,
    id: uuid::Uuid,
    backend: &str,
) -> AppResult<bool> {
    let (ours, owned) = sqlx::query_as::<_, (bool, bool)>(
        r#"SELECT
        EXISTS (SELECT 1 FROM "GameChallenges" c JOIN "Containers" a ON a.id=c.test_container_id
                WHERE c.game_id=$1 AND c.id=$2 AND a.id=$3 AND a.container_id=$4),
        EXISTS (SELECT 1 FROM "Containers" WHERE id=$3 OR container_id=$4)"#,
    )
    .bind(game)
    .bind(challenge)
    .bind(id)
    .bind(backend)
    .fetch_one(pool)
    .await?;
    if owned && !ours {
        return Err(AppError::conflict(
            "Preview ownership changed. Reload the challenge.",
        ));
    }
    Ok(ours)
}

pub(crate) fn busy() -> AppError {
    AppError::overloaded("Challenge preview is changing. Retry shortly.", 2)
}

/// Owner lookup precedes the lifecycle lock. The game, reverse pointer and
/// backend identity must still agree after any wait for that lock.
pub(crate) async fn still_owned(
    db: &mut PgConnection,
    lifecycle_key: &str,
    challenge: i32,
    id: uuid::Uuid,
    backend: &str,
) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"SELECT EXISTS (
            SELECT 1 FROM "GameChallenges" c JOIN "Containers" a ON a.id=c.test_container_id
            WHERE 'test-containers-game:' || c.game_id::text = $1
              AND c.id=$2 AND a.id=$3 AND a.container_id=$4
              AND a.game_instance_id IS NULL AND a.exercise_instance_id IS NULL
              AND a.ad_team_service_id IS NULL
        )"#,
    )
    .bind(lifecycle_key)
    .bind(challenge)
    .bind(id)
    .bind(backend)
    .fetch_one(db)
    .await?)
}

pub(crate) async fn lock_for_finalization(
    tx: &mut Transaction<'_, Postgres>,
    game: i32,
) -> AppResult<()> {
    let key = format!("test-containers-game:{game}");
    if !crate::utils::single_flight::try_acquire_transaction_advisory_lock(tx, &key).await? {
        return Err(busy());
    }
    Ok(())
}

/// Only a dangling pointer may be cleared in the final transaction. A late
/// preview, a failed destroy or an in-flight teardown keeps its retry owner.
pub(crate) async fn require_drained(
    db: &mut PgConnection,
    game: i32,
    challenge: Option<i32>,
) -> AppResult<()> {
    sqlx::query(r#"UPDATE "GameChallenges" c SET test_container_id=NULL
          WHERE c.game_id=$1 AND ($2::integer IS NULL OR c.id=$2)
            AND c.test_container_id IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM "Containers" a WHERE a.id=c.test_container_id)
            AND NOT EXISTS (SELECT 1 FROM "ManagedContainerReapOperations" r WHERE r.container_id=c.test_container_id)"#)
        .bind(game).bind(challenge).execute(&mut *db).await?;
    let pending = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
        SELECT 1 FROM "GameChallenges" c
        WHERE c.game_id=$1 AND ($2::integer IS NULL OR c.id=$2) AND c.test_container_id IS NOT NULL
    )"#,
    )
    .bind(game)
    .bind(challenge)
    .fetch_one(db)
    .await?;
    if pending {
        return Err(busy());
    }
    Ok(())
}

/// Must be checked under the same test lifecycle fence used when claiming
/// the reaper. A retained claim means the backend may already be gone.
pub(crate) async fn require_idle(
    db: &mut PgConnection,
    game: i32,
    challenge: i32,
) -> AppResult<()> {
    let claimed = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
        SELECT 1 FROM "GameChallenges" c JOIN "ManagedContainerReapOperations" r
          ON r.container_id=c.test_container_id WHERE c.game_id=$1 AND c.id=$2
    )"#,
    )
    .bind(game)
    .bind(challenge)
    .fetch_one(db)
    .await?;
    if claimed {
        return Err(busy());
    }
    Ok(())
}
