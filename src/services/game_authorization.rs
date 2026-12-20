//! Shared authorization for organizer application operations.

use crate::app_state::SharedState;
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::models::data::game_manager;
use crate::utils::error::AppError;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

/// Recheck the actor after admission and keep the authority rows locked
/// through commit. Re-enter this function after releasing control for runtime I/O.
pub(crate) async fn organizer_control<'db>(
    st: &SharedState,
    actor: &CurrentUser,
    game_id: i32,
    transition: Option<&'db mut crate::utils::single_flight::PgSessionAdvisoryLock>,
) -> Result<super::ad_engine::GameControlLock<'db>, AppError> {
    let mut control = super::ad_engine::acquire_game_control(&st.db, game_id, transition).await?;
    lock_game_organizer(control.transaction_mut(), actor, game_id).await?;
    Ok(control)
}

/// Hold a live credential and, for non-admins, the event assignment until the
/// write commits. A preview or a cached role alone cannot authorize a change.
pub(crate) async fn lock_game_organizer(
    db: &mut sqlx::PgConnection,
    actor: &CurrentUser,
    game_id: i32,
) -> Result<(), AppError> {
    if actor.is_admin() {
        return super::admin_accounts::require_actor(db, actor).await;
    }
    if actor.role == crate::utils::enums::Role::Banned {
        return Err(AppError::Forbidden);
    }
    sqlx::query(
        r#"SELECT 1 FROM "AspNetUsers" u
           JOIN "GameManagers" m ON m.user_id=u.id AND m.game_id=$1
           WHERE u.id=$2 AND u.security_stamp=$3 AND u.role=$4
           FOR SHARE OF u,m"#,
    )
    .bind(game_id)
    .bind(actor.id)
    .bind(&actor.security_stamp)
    .bind(actor.role as i16)
    .fetch_optional(db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .map(|_| ())
    .ok_or(AppError::Forbidden)
}

/// Authorize a game-scoped edit. Succeeds when the caller is a platform admin,
/// or a co-organizer (a `game_manager` row exists for `(game_id, user.id)`).
/// Mirrors RSCTF `[RequireGameAdmin]` (`EventManager` membership OR the `Admin`
/// role), letting a manager edit THEIR game without platform-wide admin.
pub(crate) async fn manager_or_admin(
    st: &SharedState,
    user: &CurrentUser,
    game_id: i32,
) -> Result<(), AppError> {
    if user.is_admin() {
        return Ok(());
    }
    let is_manager = game_manager::Entity::find()
        .filter(game_manager::Column::GameId.eq(game_id))
        .filter(game_manager::Column::UserId.eq(user.id))
        .count(&st.db)
        .await?
        > 0;
    if is_manager {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}
