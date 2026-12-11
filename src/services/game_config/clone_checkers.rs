//! Validate inherited checker environments before acquiring the clone transaction.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::app_state::SharedState;
use crate::utils::error::{AppError, AppResult};

pub(crate) const MAX_CLONE_CHALLENGES: i64 = 500;

pub(crate) fn validate_clone_source_revisions(
    expected: (i64, i64),
    observed: (i64, i64),
) -> AppResult<()> {
    let (game_revision, challenge_revision) = observed;
    if expected != observed {
        return Err(AppError::conflict(format!(
            "Source game changed before cloning (current revisions: {game_revision}/{challenge_revision})"
        )));
    }
    Ok(())
}

pub(crate) async fn verify_clone_checkers(
    st: &SharedState,
    game_id: i32,
    expected_revisions: (i64, i64),
) -> AppResult<()> {
    let (game_revision, challenge_revision, paths): (i64, i64, Vec<String>) = sqlx::query_as(
        r#"SELECT game.configuration_revision, game.challenge_configuration_revision,
                 ARRAY(SELECT DISTINCT challenge.ad_checker_image FROM "GameChallenges" challenge
                        WHERE challenge.game_id = game.id AND NULLIF(BTRIM(challenge.ad_checker_image), '') IS NOT NULL
                        LIMIT $2)
            FROM "Games" game WHERE game.id = $1"#,
    )
    .bind(game_id)
    .bind(MAX_CLONE_CHALLENGES + 1)
    .fetch_optional(st.pg())
    .await?
    .ok_or_else(|| AppError::not_found("Game not found"))?;
    validate_clone_source_revisions(expected_revisions, (game_revision, challenge_revision))?;
    if paths.len() > MAX_CLONE_CHALLENGES as usize {
        return Err(AppError::bad_request(
            "Source exceeds the clone limit of 500 challenges",
        ));
    }
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        let storage_root = std::path::Path::new(&st.config.storage_root);
        for path in paths {
            crate::services::git_sync::validate_checker_environment(storage_root, &path).await?;
        }
        Ok(())
    })
    .await
    .map_err(|_| AppError::conflict("Source checker verification timed out"))?
}
