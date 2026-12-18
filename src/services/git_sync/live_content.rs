//! A live scan can publish player-facing content for an existing binding only.
//! No build, checker, source archive, patch policy or grading work runs here.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::attach::{publish_attachment_locked, AttachmentIntent};
use super::fence::{ImportScope, ImportSnapshot};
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

#[derive(PartialEq, Eq, Debug)]
pub(crate) enum LiveUpdate {
    Updated,
    Unchanged,
    Skipped,
}

/// The caller derives the source path from the immutable checkout snapshot.
pub(crate) async fn sync_existing(
    st: &SharedState,
    game_id: i32,
    manifest: &Path,
    source: &str,
) -> AppResult<LiveUpdate> {
    let snapshot = snapshot_import(
        st,
        game_id,
        manifest,
        None,
        Some(source),
        ImportScope::LiveContent,
    )
    .await?;
    let Some(challenge) = snapshot.existing.as_ref() else {
        return Ok(LiveUpdate::Skipped);
    };
    let raw = tokio::fs::read_to_string(manifest)
        .await
        .map_err(|e| AppError::internal(format!("git_sync: read manifest: {e}")))?;
    let model: ChallengeYaml = serde_norway::from_str(&raw)
        .map_err(|e| AppError::bad_request(format!("invalid challenge.yaml: {e}")))?;
    if model.ignore == Some(true) {
        return Ok(LiveUpdate::Skipped);
    }
    if parse_enum::<ChallengeType>(model.challenge_type.as_deref().unwrap_or_default())
        != Some(challenge.challenge_type)
    {
        return Err(AppError::bad_request(
            "Live sync requires the existing challenge type",
        ));
    }
    let package = manifest
        .parent()
        .ok_or_else(|| AppError::bad_request("Missing package directory"))?;
    let attachment = stage_attachment(st, game_id, package, model.provide.as_deref(), true).await;
    let result = publish(st, &snapshot, &model, &attachment).await;
    if result.is_err() {
        discard_attachment(st, &attachment).await;
    }
    result
}

async fn publish(
    st: &SharedState,
    snapshot: &ImportSnapshot,
    model: &ChallengeYaml,
    attachment: &AttachmentIntent,
) -> AppResult<LiveUpdate> {
    let challenge = snapshot
        .existing
        .as_ref()
        .ok_or_else(|| AppError::conflict("Missing challenge"))?;
    let title = model
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad_request("challenge.yaml missing 'name'"))?;
    let (content, hints, released) = challenge_text(model, Some(challenge))?;
    let mut fence = reacquire_import(st, challenge.game_id, snapshot, None).await?;
    let tx = fence.transaction_mut();
    let post_commit = publish_attachment_locked(tx, challenge.id, attachment, true).await?;
    // The attachment owner swap and text change must commit together. Do not
    // invalidate an organizer's edit revision on a byte-identical rescan.
    let changed = sqlx::query(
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
    .await?
    .rows_affected();
    let committed = fence.release().await;
    finish_attachment_post_commit(st, post_commit).await;
    committed?;
    Ok(if changed == 1 {
        LiveUpdate::Updated
    } else {
        LiveUpdate::Unchanged
    })
}
