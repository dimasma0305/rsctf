//! Paged rosters and revisioned team-profile writes.

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{TeamInfoModel, TeamUpdateModel, TeamUserInfoModel};
use crate::services::team_mutations::{load_profile, write_profile, TeamProfileRow};
use crate::utils::error::{is_unique_violation, AppError, AppResult};

const PROFILE_MUTATIONS_PER_MINUTE: i64 = 8;
const PROFILE_MUTATION_RETRY_SECONDS: u64 = 8;

#[derive(sqlx::FromRow)]
struct TeamMemberRow {
    member_count: i64,
    id: Uuid,
    user_name: Option<String>,
    bio: String,
    avatar_hash: Option<String>,
    captain: bool,
}

fn avatar_url(hash: Option<String>) -> Option<String> {
    hash.map(|hash| format!("/assets/{hash}/avatar"))
}

pub(super) async fn read_page(
    pool: &sqlx::PgPool,
    id: i32,
    offset: u32,
) -> AppResult<TeamInfoModel> {
    let mut connection = pool
        .acquire()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let profile = load_profile(&mut connection, id, false).await?;
    load_info_page(&mut connection, profile, offset).await
}

pub(super) async fn load_info(
    connection: &mut PgConnection,
    profile: TeamProfileRow,
) -> AppResult<TeamInfoModel> {
    load_info_page(connection, profile, 0).await
}

async fn load_info_page(
    connection: &mut PgConnection,
    profile: TeamProfileRow,
    offset: u32,
) -> AppResult<TeamInfoModel> {
    let members = sqlx::query_as::<_, TeamMemberRow>(
        r#"WITH member_ids AS (
               SELECT captain_id AS user_id FROM "Teams" WHERE id = $1
               UNION
               SELECT user_id FROM "TeamMembers" WHERE team_id = $1
           )
           SELECT users.id, users.user_name, users.bio, users.avatar_hash,
                  COUNT(*) OVER () AS member_count,
                  users.id = teams.captain_id AS captain
             FROM member_ids
             JOIN "AspNetUsers" users ON users.id = member_ids.user_id
             JOIN "Teams" teams ON teams.id = $1
            ORDER BY captain DESC, users.id LIMIT $2 OFFSET $3"#,
    )
    .bind(profile.id)
    .bind(super::reads::PAGE_SIZE)
    .bind(i64::from(offset))
    .fetch_all(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let member_count = members.first().map(|member| member.member_count);
    let members = members
        .into_iter()
        .map(|member| TeamUserInfoModel {
            id: member.id,
            user_name: member.user_name,
            bio: Some(member.bio),
            avatar: avatar_url(member.avatar_hash),
            captain: member.captain,
            real_name: String::new(),
            student_number: String::new(),
        })
        .collect();
    Ok(TeamInfoModel {
        members: Some(members),
        member_count,
        ..summary(profile)
    })
}

pub(super) fn summary(profile: TeamProfileRow) -> TeamInfoModel {
    TeamInfoModel {
        id: profile.id,
        name: profile.name,
        bio: profile.bio,
        avatar: avatar_url(profile.avatar_hash),
        locked: profile.locked,
        profile_revision: profile.profile_revision,
        members: None,
        total_teams: None,
        max_teams_per_user: None,
        member_count: None,
    }
}

fn request_digest(model: &TeamUpdateModel) -> AppResult<String> {
    let bytes = serde_json::to_vec(model)
        .map_err(|error| AppError::internal(format!("could not encode team update: {error}")))?;
    Ok(crate::utils::codec::sha256_hex(&bytes))
}

async fn replay_operation(
    connection: &mut PgConnection,
    operation_id: Uuid,
    team_id: i32,
    actor_user_id: Uuid,
    digest: &str,
) -> AppResult<Option<TeamInfoModel>> {
    let row = sqlx::query_as::<_, (i32, Uuid, String, sqlx::types::Json<TeamInfoModel>)>(
        r#"SELECT team_id, actor_user_id, request_digest, result
             FROM "TeamProfileOperations" WHERE operation_id = $1"#,
    )
    .bind(operation_id)
    .fetch_optional(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((stored_team, stored_actor, stored_digest, result)) = row else {
        return Ok(None);
    };
    if stored_team != team_id || stored_actor != actor_user_id || stored_digest != digest {
        return Err(AppError::conflict(
            "The team operation ID was already used for a different request",
        ));
    }
    Ok(Some(result.0))
}

async fn store_operation(
    connection: &mut PgConnection,
    operation_id: Uuid,
    team_id: i32,
    actor_user_id: Uuid,
    digest: &str,
    expected_revision: i64,
    result: &TeamInfoModel,
) -> AppResult<()> {
    let inserted = sqlx::query(
        r#"INSERT INTO "TeamProfileOperations"
               (operation_id, team_id, actor_user_id, request_digest,
                expected_revision, result_revision, result)
           VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
    )
    .bind(operation_id)
    .bind(team_id)
    .bind(actor_user_id)
    .bind(digest)
    .bind(expected_revision)
    .bind(result.profile_revision)
    .bind(sqlx::types::Json(result))
    .execute(connection)
    .await;
    match inserted {
        Ok(_) => Ok(()),
        Err(error) if is_unique_violation(&error) => Err(AppError::conflict(
            "The team operation ID was already used for a different request",
        )),
        Err(error) => Err(AppError::internal(error.to_string())),
    }
}

pub(super) async fn enforce_mutation_budget(
    connection: &mut PgConnection,
    team_id: i32,
    actor_user_id: Uuid,
) -> AppResult<()> {
    let recent = sqlx::query_scalar::<_, i64>(
        r#"SELECT COUNT(*) FROM "TeamProfileOperations"
            WHERE team_id = $1 AND actor_user_id = $2
              AND result_revision > expected_revision
              AND created_at_utc >= CURRENT_TIMESTAMP - INTERVAL '1 minute'"#,
    )
    .bind(team_id)
    .bind(actor_user_id)
    .fetch_one(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if recent >= PROFILE_MUTATIONS_PER_MINUTE {
        return Err(AppError::too_many_requests(PROFILE_MUTATION_RETRY_SECONDS));
    }
    Ok(())
}

pub(super) async fn replay_avatar_operation(
    connection: &mut PgConnection,
    operation_id: Uuid,
    team_id: i32,
    actor_user_id: Uuid,
    digest: &str,
) -> AppResult<Option<String>> {
    let row = sqlx::query_as::<_, (i32, Uuid, String, serde_json::Value)>(
        r#"SELECT team_id, actor_user_id, request_digest, result
             FROM "TeamProfileOperations" WHERE operation_id = $1"#,
    )
    .bind(operation_id)
    .fetch_optional(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((stored_team, stored_actor, stored_digest, result)) = row else {
        return Ok(None);
    };
    if stored_team != team_id || stored_actor != actor_user_id || stored_digest != digest {
        return Err(AppError::conflict(
            "The team operation ID was already used for a different request",
        ));
    }
    result
        .as_str()
        .map(|value| Some(value.to_string()))
        .ok_or_else(|| AppError::internal("avatar operation result has an invalid shape"))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn store_avatar_operation(
    connection: &mut PgConnection,
    operation_id: Uuid,
    team_id: i32,
    actor_user_id: Uuid,
    digest: &str,
    expected_revision: i64,
    result_revision: i64,
    result: &str,
) -> AppResult<()> {
    let inserted = sqlx::query(
        r#"INSERT INTO "TeamProfileOperations"
               (operation_id, team_id, actor_user_id, request_digest,
                expected_revision, result_revision, result)
           VALUES ($1, $2, $3, $4, $5, $6, to_jsonb($7::TEXT))"#,
    )
    .bind(operation_id)
    .bind(team_id)
    .bind(actor_user_id)
    .bind(digest)
    .bind(expected_revision)
    .bind(result_revision)
    .bind(result)
    .execute(connection)
    .await;
    match inserted {
        Ok(_) => Ok(()),
        Err(error) if is_unique_violation(&error) => Err(AppError::conflict(
            "The team operation ID was already used for a different request",
        )),
        Err(error) => Err(AppError::internal(error.to_string())),
    }
}

/// Apply one captain profile edit while retaining the caller's roster transaction.
pub(super) async fn update_locked(
    transaction: &mut Transaction<'_, Postgres>,
    team_id: i32,
    actor_user_id: Uuid,
    mut model: TeamUpdateModel,
) -> AppResult<TeamInfoModel> {
    let operation_id = model
        .operation_id
        .ok_or_else(|| AppError::bad_request("operationId is required"))?;
    if operation_id.is_nil() {
        return Err(AppError::bad_request("operationId must be a non-zero UUID"));
    }
    if model.profile_revision < 0 {
        return Err(AppError::bad_request(
            "profileRevision must not be negative",
        ));
    }
    model.name = model.name.map(|name| name.trim().to_string());
    super::validate_team_profile(model.name.as_deref(), model.bio.as_deref())?;
    let digest = request_digest(&model)?;

    let preflight = load_profile(transaction, team_id, false).await?;
    if preflight.captain_id != actor_user_id {
        return Err(AppError::Forbidden);
    }
    if let Some(result) =
        replay_operation(transaction, operation_id, team_id, actor_user_id, &digest).await?
    {
        return Ok(result);
    }

    super::ensure_roster_change_allowed(transaction, team_id).await?;
    let current = load_profile(transaction, team_id, true).await?;
    if current.captain_id != actor_user_id {
        return Err(AppError::Forbidden);
    }
    if current.profile_revision != model.profile_revision {
        return Err(AppError::conflict(
            "Team profile changed in another request; reload and try again",
        ));
    }
    enforce_mutation_budget(transaction, team_id, actor_user_id).await?;

    let requested_name = model.name.unwrap_or_else(|| current.name.clone());
    let requested_bio = model.bio.or_else(|| current.bio.clone());
    if requested_name == current.name && requested_bio == current.bio {
        let result = load_info(transaction, current).await?;
        store_operation(
            transaction,
            operation_id,
            team_id,
            actor_user_id,
            &digest,
            model.profile_revision,
            &result,
        )
        .await?;
        return Ok(result);
    }

    let updated = write_profile(
        transaction,
        &current,
        &requested_name,
        requested_bio.as_deref(),
        current.locked,
    )
    .await?;
    let result = load_info(transaction, updated).await?;
    store_operation(
        transaction,
        operation_id,
        team_id,
        actor_user_id,
        &digest,
        model.profile_revision,
        &result,
    )
    .await?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_digest_ignores_operation_identity_but_keeps_revision() {
        let first = TeamUpdateModel {
            name: Some("team".into()),
            bio: Some("bio".into()),
            profile_revision: 4,
            operation_id: Some(Uuid::new_v4()),
        };
        let second = TeamUpdateModel {
            name: Some("team".into()),
            bio: Some("bio".into()),
            profile_revision: 4,
            operation_id: Some(Uuid::new_v4()),
        };
        let third = TeamUpdateModel {
            name: Some("team".into()),
            bio: Some("bio".into()),
            profile_revision: 5,
            operation_id: second.operation_id,
        };
        assert_eq!(
            request_digest(&first).unwrap(),
            request_digest(&second).unwrap()
        );
        assert_ne!(
            request_digest(&second).unwrap(),
            request_digest(&third).unwrap()
        );
    }
}
