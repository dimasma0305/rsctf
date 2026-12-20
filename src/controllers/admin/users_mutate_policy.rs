//! Transition rules and serialized preconditions for admin user mutations.

use uuid::Uuid;

use crate::app_state::SharedState;

use crate::utils::enums::Role;
use crate::utils::error::{AppError, AppResult};

pub(super) fn role_request_requires_shared_revocation(requested: Option<Role>) -> bool {
    requested == Some(Role::Banned)
}

pub(super) fn account_lifecycle_key(user_id: Uuid) -> String {
    format!("account-lifecycle:{user_id}")
}

pub(super) async fn affected_team_ids(pool: &sqlx::PgPool, user_id: Uuid) -> AppResult<Vec<i32>> {
    sqlx::query_scalar(
        r#"SELECT team_id FROM "TeamMembers" WHERE user_id = $1
           UNION
           SELECT team_id FROM "UserParticipations" WHERE user_id = $1
           UNION
           SELECT id AS team_id FROM "Teams" WHERE captain_id = $1
           ORDER BY team_id"#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

pub(super) async fn revoke_user_shared_teams(st: &SharedState, user_id: Uuid) -> AppResult<()> {
    for team_id in affected_team_ids(st.pg(), user_id).await? {
        let mut roster =
            crate::controllers::team::acquire_roster_mutation(st.pg(), team_id).await?;
        let parts = crate::services::team_mutations::removal::SuspendedTeam::prepare(
            roster.transaction_mut(),
            crate::services::team_mutations::TeamId(team_id),
        )
        .await?;
        roster.release().await?;
        parts.reconcile(st).await?;
        crate::controllers::team::invalidate_removed_membership_cache(st, user_id, &parts.games)
            .await;
    }
    Ok(())
}
