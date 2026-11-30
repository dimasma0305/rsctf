//! Verify knowledge of a flag planted in the caller's own hosted service.
use super::*;
use crate::controllers::game::ad::submit::{is_plausible_flag, AD_FLAG_LIFETIME_TICKS_DEFAULT};
use axum::http::StatusCode;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Proof {
    flag: String,
}

const INSERT_UNLOCK: &str = r#"
WITH current_round AS (
    SELECT number FROM "AdRounds"
    WHERE game_id=$1 AND NOT finalized ORDER BY number DESC LIMIT 1
)
INSERT INTO "AdPatchUnlocks" (service_id)
SELECT flag.team_service_id
FROM "AdFlags" flag
JOIN "AdRounds" planted ON planted.id=flag.round_id AND planted.game_id=$1
JOIN "Games" g ON g.id=planted.game_id
JOIN "AdPatchStarters" starter ON starter.challenge_id=$2
CROSS JOIN current_round latest
WHERE flag.team_service_id=$3 AND flag.flag=$4 AND starter.zip_patch_enabled
  AND planted.start_time_utc > starter.zip_proof_after
  AND planted.number BETWEEN latest.number
      - LEAST(50,GREATEST(COALESCE(g.ad_flag_lifetime_ticks,$5),1)) + 1 AND latest.number
  AND g.start_time_utc <= clock_timestamp() AND clock_timestamp() < g.end_time_utc
LIMIT 1
ON CONFLICT (service_id) DO NOTHING
"#;

pub(in crate::controllers::game::ad) async fn submit(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    Json(proof): Json<Proof>,
) -> AppResult<StatusCode> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, access) = lock_starter(st.pg(), who, challenge).await?;
    let access = access
        .filter(|access| access.zip_patch_enabled)
        .ok_or_else(missing)?;
    if !access.patch_unlocked {
        let flag = proof.flag.trim();
        if !is_plausible_flag(flag) {
            return Err(invalid_flag());
        }
        let db = &mut **roster.transaction_mut();
        let written = sqlx::query(INSERT_UNLOCK)
            .bind(game)
            .bind(challenge)
            .bind(service)
            .bind(flag)
            .bind(AD_FLAG_LIFETIME_TICKS_DEFAULT)
            .execute(&mut *db)
            .await
            .map_err(revisions::db_error)?;
        if written.rows_affected() == 0
            && !sqlx::query_scalar::<_, bool>(
                r#"SELECT EXISTS(SELECT 1 FROM "AdPatchUnlocks" WHERE service_id=$1)"#,
            )
            .bind(service)
            .fetch_one(db)
            .await
            .map_err(revisions::db_error)?
        {
            return Err(invalid_flag());
        }
    }
    roster.release().await?;
    Ok(StatusCode::NO_CONTENT)
}

fn invalid_flag() -> AppError {
    AppError::bad_request(
        "Enter a valid recent flag from your own service after ZIP patching was enabled.",
    )
}
