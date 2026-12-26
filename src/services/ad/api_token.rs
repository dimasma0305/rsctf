//! Authentication primitives for participation-scoped A&D automation tokens.
//!
//! The HTTP limiter and the player controllers both need the same credential
//! decision. Keeping it here avoids duplicating the security rules or making a
//! middleware depend on a controller module.

use sha2::{Digest, Sha256};

use crate::models::data::participation;
use crate::utils::enums::ParticipationStatus;
use crate::utils::error::{AppError, AppResult};

pub const PREFIX: &str = "ad_";
pub const PERSONAL_PREFIX: &str = "adp_";
const ENCODED_SECRET_LEN: usize = 43;

/// A token that was resolved against the current database roster.
#[derive(Clone, Debug)]
pub struct VerifiedTeamToken {
    pub participation: participation::Model,
    /// Fixed-size, non-secret limiter identity. This is the persisted SHA-256
    /// digest, namespaced so it cannot collide with a session identity.
    pub partition_key: String,
}

/// Request marker set after the global middleware has already queried a
/// syntactically valid A&D bearer token and found no current credential. Dual-
/// auth handlers treat this as a terminal 401 instead of repeating the same DB
/// lookup during extraction.
#[derive(Clone, Copy, Debug)]
pub struct RejectedTeamToken;

type AuthenticatedTokenRow = (i32, String, Option<i32>, i32, i32, Option<i32>, i32, bool);

const AUTHENTICATE_SQL: &str = r#"
    WITH candidate AS MATERIALIZED (
         SELECT credential.id AS credential_id,
                participation.id,
                participation.token,
                participation.writeup_id,
                participation.game_id,
                participation.team_id,
                participation.division_id,
                participation.suspicion_score
           FROM "AdTeamApiTokens" credential
           JOIN "Participations" participation
             ON participation.id = credential.participation_id
            AND participation.status = $2
           JOIN "Teams" team ON team.id = participation.team_id
          WHERE credential.token_hash = $1
            AND NOT team.deletion_pending
            AND NOT EXISTS (
                SELECT 1
                  FROM (
                      SELECT team.captain_id AS user_id
                      UNION
                      SELECT member.user_id
                        FROM "TeamMembers" member
                       WHERE member.team_id = team.id
                  ) roster
                  LEFT JOIN "AspNetUsers" account ON account.id = roster.user_id
                 WHERE account.id IS NULL OR account.role = 0
            )
          LIMIT 1
       ), usage_update AS (
         UPDATE "AdTeamApiTokens" credential
            SET last_used_at_utc = now()
           FROM candidate
          WHERE credential.id = candidate.credential_id
            AND (
                credential.last_used_at_utc IS NULL
                OR credential.last_used_at_utc < now() - interval '30 seconds'
            )
          RETURNING credential.id
       )
       SELECT candidate.id,
              candidate.token,
              candidate.writeup_id,
              candidate.game_id,
              candidate.team_id,
              candidate.division_id,
              candidate.suspicion_score,
              EXISTS(SELECT 1 FROM usage_update)
         FROM candidate
"#;

/// Return a borrowed bearer credential without allocating.
pub fn bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Exact public shape emitted by the token generator. Reject malformed `ad_`
/// candidates before hashing or touching PostgreSQL.
pub fn is_well_formed(token: &str) -> bool {
    let Some(secret) = token
        .strip_prefix(PREFIX)
        .or_else(|| token.strip_prefix(PERSONAL_PREFIX))
    else {
        return false;
    };
    secret.len() == ENCODED_SECRET_LEN
        && secret
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// SHA-256 hex persisted in `AdTeamApiTokens.token_hash`.
pub fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Resolve one A&D credential in a single database round trip.
///
/// The materialized candidate validates the token, accepted participation,
/// owning team, and every current team member (including the captain). The DML
/// CTE updates usage at most once per 30 seconds, atomically across replicas;
/// ordinary polling therefore performs no write and takes no row lock.
pub async fn authenticate(
    pool: &sqlx::PgPool,
    token: &str,
) -> AppResult<Option<VerifiedTeamToken>> {
    authenticate_with(pool, token).await
}

/// Reauthenticate on a transaction that already owns the team-roster read
/// fence. This closes the gap between middleware verification and a later
/// capability-cache lookup after a kick or token revocation.
pub(crate) async fn authenticate_on(
    connection: &mut sqlx::PgConnection,
    token: &str,
) -> AppResult<Option<VerifiedTeamToken>> {
    authenticate_with(&mut *connection, token).await
}

async fn authenticate_with<'e, E>(executor: E, token: &str) -> AppResult<Option<VerifiedTeamToken>>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    if !is_well_formed(token) {
        return Ok(None);
    }
    let token_hash = hash(token);
    let row = if token.starts_with(PERSONAL_PREFIX) {
        authenticate_player(executor, &token_hash).await?
    } else {
        sqlx::query_as::<_, AuthenticatedTokenRow>(AUTHENTICATE_SQL)
            .bind(&token_hash)
            .bind(ParticipationStatus::Accepted as i16)
            .fetch_optional(executor)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
    };
    Ok(row.map(
        |(id, token, writeup_id, game_id, team_id, division_id, suspicion_score, _updated)| {
            VerifiedTeamToken {
                participation: participation::Model {
                    id,
                    status: ParticipationStatus::Accepted,
                    token,
                    writeup_id,
                    game_id,
                    team_id,
                    division_id,
                    suspicion_score,
                    competitive_admitted_at_utc: None,
                },
                partition_key: format!("ad:{token_hash}"),
            }
        },
    ))
}

// These tokens are accepted only on the submission route. The credential
// and account are locked and checked again in the adjudication transaction.
const PERSONAL_SQL: &str = concat!(
    r#"WITH candidate AS MATERIALIZED (
        SELECT p.id, p.token, p.writeup_id, p.game_id, p.team_id, p.division_id,
               p.suspicion_score, account.security_stamp, t.owner_stamp_digest, t.user_id
          FROM "AdPlayerApiTokens" t
          JOIN "Participations" p ON p.id = t.participation_id AND p.status = $2
          JOIN "Teams" team ON team.id = p.team_id
          JOIN "AspNetUsers" account ON account.id = t.user_id
          JOIN "UserParticipations" u ON u.user_id = t.user_id AND u.participation_id = p.id
                                      AND u.game_id = p.game_id AND u.team_id = p.team_id
         WHERE t.token_hash = $1 AND account.email_confirmed AND account.security_stamp <> ''
           AND (team.captain_id = t.user_id OR EXISTS (
               SELECT 1 FROM "TeamMembers" m WHERE m.team_id = p.team_id AND m.user_id = t.user_id))
           AND "#,
    super::roster::shared_credential_team_predicate_sql!("team", "$3"),
    r#"), touched AS (
       UPDATE "AdPlayerApiTokens" t SET last_used_at_utc = now()
         FROM candidate c WHERE t.participation_id = c.id AND t.user_id = c.user_id
           AND t.token_hash = $1 AND (t.last_used_at_utc IS NULL OR t.last_used_at_utc < now() - interval '30 seconds')
       RETURNING 1
    )
    SELECT id, token, writeup_id, game_id, team_id, division_id, suspicion_score,
           security_stamp, owner_stamp_digest FROM candidate"#
);

async fn authenticate_player<'e, E: sqlx::Executor<'e, Database = sqlx::Postgres>>(
    executor: E,
    hash: &str,
) -> AppResult<Option<AuthenticatedTokenRow>> {
    type PlayerRow = (
        i32,
        String,
        Option<i32>,
        i32,
        i32,
        Option<i32>,
        i32,
        String,
        Vec<u8>,
    );
    let row = sqlx::query_as::<_, PlayerRow>(PERSONAL_SQL)
        .bind(hash)
        .bind(ParticipationStatus::Accepted as i16)
        .bind(crate::utils::enums::Role::Banned as i16)
        .fetch_optional(executor)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(row.and_then(
        |(id, token, writeup, game, team, division, score, stamp, digest)| {
            (crate::services::managed_api_token::owner_stamp_digest(&stamp) == digest)
                .then_some((id, token, writeup, game, team, division, score, false))
        },
    ))
}

pub(crate) async fn personal_submitter_on(
    connection: &mut sqlx::PgConnection,
    token: &str,
    part: &participation::Model,
) -> AppResult<Option<uuid::Uuid>> {
    let owner = sqlx::query_as::<_, (uuid::Uuid, String, Vec<u8>)>(
        r#"SELECT t.user_id, account.security_stamp, t.owner_stamp_digest
             FROM "AdPlayerApiTokens" t JOIN "AspNetUsers" account ON account.id = t.user_id
            WHERE t.participation_id=$1 AND t.token_hash=$2 FOR SHARE OF t, account"#,
    )
    .bind(part.id)
    .bind(hash(token))
    .fetch_optional(&mut *connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((user_id, stamp, digest)) = owner else {
        return Ok(None);
    };
    if stamp.is_empty() || crate::services::managed_api_token::owner_stamp_digest(&stamp) != digest
    {
        return Ok(None);
    }
    let live = super::roster::user_allows_shared_credentials_on(
        connection,
        user_id,
        &stamp,
        part.game_id,
        part.team_id,
        part.id,
    )
    .await?;
    Ok(live.then_some(user_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_generated_token_shape() {
        let token = format!("{PREFIX}{}", "a".repeat(ENCODED_SECRET_LEN));
        assert!(is_well_formed(&token));
        assert!(is_well_formed(&format!(
            "{PREFIX}{}",
            "-_0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcde"
        )));
        assert!(!is_well_formed("ad_short"));
        assert!(!is_well_formed(&format!("{PREFIX}{}=", "a".repeat(42))));
        assert!(!is_well_formed(&format!("{PREFIX}{}", "a".repeat(44))));
        assert!(!is_well_formed(&format!(
            "{PREFIX}{}",
            "a".repeat(42) + "/"
        )));
    }

    #[test]
    fn hash_is_fixed_size_and_namespaced_at_use() {
        let digest = hash(&format!("{PREFIX}{}", "a".repeat(ENCODED_SECRET_LEN)));
        assert_eq!(digest.len(), 64);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}
