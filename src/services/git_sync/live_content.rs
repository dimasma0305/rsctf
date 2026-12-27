//! Publish visible text and its staged handout in the same transaction.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::*;

pub(super) fn challenge_text(
    model: &ChallengeYaml,
    existing: Option<&game_challenge::Model>,
) -> AppResult<(String, Option<serde_json::Value>, i32)> {
    let description = model.description.as_deref().unwrap_or_default();
    let content = match model
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(author) => format!("Author: **{author}**\n\n{description}"),
        None => description.to_owned(),
    };
    let next = model.hints.as_deref().unwrap_or_default();
    let hints = (!next.is_empty())
        .then(|| serde_json::to_value(next))
        .transpose()
        .map_err(|e| AppError::internal(format!("git_sync: encode hints: {e}")))?;
    let released = existing.map_or(0, |challenge| {
        crate::utils::challenge_hints::retained_release_count(
            challenge.hints.as_ref(),
            next,
            challenge.released_hint_count,
        )
    });
    Ok((content, hints, released))
}

pub(super) async fn publish(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    challenge: &game_challenge::Model,
    model: &ChallengeYaml,
) -> AppResult<()> {
    let title = model
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad_request("challenge.yaml missing 'name'"))?;
    let (content, hints, released) = challenge_text(model, Some(challenge))?;
    // The attachment owner swap and text change must commit together. Do not
    // invalidate an organizer's edit revision on a byte-identical rescan.
    sqlx::query(
        r#"UPDATE "GameChallenges"
              SET title = $3, content = $4, hints = $5, released_hint_count = $6,
                  revision = revision + 1
            WHERE id = $1 AND game_id = $2 AND NOT deletion_pending
              AND (title IS DISTINCT FROM $3 OR content IS DISTINCT FROM $4
                   OR hints::jsonb IS DISTINCT FROM $5::jsonb
                   OR released_hint_count IS DISTINCT FROM $6
                   OR attachment_id IS DISTINCT FROM $7)"#,
    )
    .bind(challenge.id)
    .bind(challenge.game_id)
    .bind(title)
    .bind(content)
    .bind(hints)
    .bind(released)
    .bind(challenge.attachment_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
