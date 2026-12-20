//! Writeup submission state + PDF upload, with ref-counted blob helpers.
use super::*;
use axum::http::HeaderMap;

#[cfg(test)]
#[path = "writeup_tests.rs"]
mod tests;

// ---------------------------------------------------------------------------
// Writeup
// ---------------------------------------------------------------------------

fn writeup_stem(game_id: i32, team_id: i32) -> String {
    format!("Writeup-{game_id}-{team_id}")
}

/// Content-addressed storage keeps the first writer's filename, even when a
/// different team or another feature subsequently publishes identical bytes.
fn writeup_display_name(game_id: i32, team_id: i32, stored_name: &str) -> String {
    let stem = writeup_stem(game_id, team_id);
    let operation = stored_name
        .strip_prefix(&stem)
        .and_then(|tail| tail.strip_prefix('-'))
        .and_then(|tail| tail.strip_suffix(".pdf"))
        .and_then(|id| Uuid::parse_str(id).ok());
    match operation {
        Some(id) => format!("{stem}-{id}.pdf"),
        None => format!("{stem}.pdf"),
    }
}

/// `GET /api/game/{id}/writeup` — writeup submission state for the caller's team.
pub async fn get_writeup(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path(id): Path<i32>,
) -> AppResult<RequestResponse<BasicWriteupInfoModel>> {
    let ctx = context_info(&st, &user, id, false).await?;

    let file = crate::services::blob_refs::current_writeup(
        st.pg(),
        ctx.game.id,
        ctx.participation.id,
        ctx.participation.team_id,
    )
    .await?;
    let model = BasicWriteupInfoModel {
        submitted: file.is_some(),
        name: file
            .as_ref()
            .map(|(name, _)| writeup_display_name(ctx.game.id, ctx.participation.team_id, name))
            .unwrap_or_else(|| "#".to_string()),
        file_size: file.map_or(0, |(_, size)| size),
        note: ctx.game.writeup_note.clone(),
    };
    Ok(RequestResponse::ok(model))
}

/// `POST /api/game/{id}/writeup` — upload a writeup PDF (multipart field `file`).
///
/// Mirrors RSCTF `SubmitWriteup`: validate the upload (non-empty, ≤20 MiB, PDF),
/// verify the play context and that the game requires a writeup and its deadline
/// has not passed, replace any previously uploaded blob, store the new one via
/// `st.storage`, and point `participation.writeup_id` at the fresh `Files` row.
pub async fn submit_writeup(
    State(st): State<SharedState>,
    user: CurrentUser,
    headers: HeaderMap,
    Path(id): Path<i32>,
    mut multipart: Multipart,
) -> AppResult<StatusCode> {
    let operation_id = crate::utils::upload::required_operation_id(&headers)?;
    // Resolve participation and policy before accepting a large body. Multipart
    // construction is lazy, so this does not buffer the upload while the checks
    // run and prevents an arbitrary authenticated account from consuming the
    // writeup budget for a game it cannot play.
    let ctx = context_info(&st, &user, id, false).await?;
    if !ctx.game.writeup_required {
        return Err(AppError::bad_request(
            "Writeup is not required for this game",
        ));
    }
    if Utc::now() > ctx.game.writeup_deadline {
        return Err(AppError::bad_request("Writeup deadline has passed"));
    }
    let _upload_reservation =
        crate::utils::upload::reserve_buffered(crate::utils::upload::WRITEUP_BODY_BYTES)?;

    // Pull the `file` field; capture metadata before `bytes()` consumes it.
    let mut file_name: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut body: Option<axum::body::Bytes> = None;
    let mut field_count = 0usize;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request(format!("multipart error: {e}")))?
    {
        field_count += 1;
        if field_count > crate::utils::upload::SINGLE_FILE_FIELD_COUNT {
            return Err(AppError::bad_request("Too many multipart fields"));
        }
        if field.name() == Some("file") {
            file_name = field.file_name().map(|s| s.to_string());
            content_type = field.content_type().map(|s| s.to_string());
            body = Some(
                field
                    .bytes()
                    .await
                    .map_err(|e| AppError::bad_request(format!("could not read file: {e}")))?,
            );
            break;
        }
    }
    let bytes = body.ok_or_else(|| AppError::bad_request("No file provided"))?;

    // Validate size + PDF type (RSCTF SubmitWriteup guards).
    if bytes.is_empty() {
        return Err(AppError::bad_request("File is empty"));
    }
    if bytes.len() > crate::utils::upload::WRITEUP_FILE_BYTES {
        return Err(AppError::bad_request("File is too large"));
    }
    // Extension check is case-SENSITIVE to match RSCTF's `Path.GetExtension(name)
    // != ".pdf"` (rejects `foo.PDF`); the client always sends a lowercase `.pdf`.
    let is_pdf = content_type.as_deref() == Some("application/pdf")
        && file_name.as_deref().is_some_and(|n| n.ends_with(".pdf"));
    if !is_pdf {
        return Err(AppError::bad_request("Only PDF files are accepted"));
    }

    let now = Utc::now();
    if now > ctx.game.writeup_deadline {
        return Err(AppError::bad_request("Writeup deadline has passed"));
    }

    let stem = writeup_stem(ctx.game.id, ctx.participation.team_id);
    let name = format!("{stem}-{operation_id}.pdf");
    let publication = crate::services::blob_refs::store_and_replace_writeup(
        st.pg(),
        st.storage.as_ref(),
        crate::services::live_roster::LiveParticipationIdentity {
            user_id: user.id,
            expected_security_stamp: &user.security_stamp,
            game_id: ctx.game.id,
            team_id: ctx.participation.team_id,
            participation_id: ctx.participation.id,
        },
        &name,
        &bytes,
    )
    .await?;
    // Schedule once, immediately after the committed swap, before the next
    // await. A lost reply may replay the receipt but is not a new submission.
    if !publication.replayed {
        crate::services::agent_artifacts::spawn_writeup_scan(
            st.clone(),
            crate::services::agent_artifacts::WriteupScan {
                game_id: ctx.game.id,
                participation_id: ctx.participation.id,
                file_name: name,
                bytes,
                uploaded_at: now,
            },
        );
    }
    crate::controllers::assets::invalidate_asset_gate(&st, &publication.blob.hash).await;
    if publication.replayed {
        return Ok(StatusCode::OK);
    }
    if let Some(old_hash) = publication.revoked_hash.as_deref() {
        crate::controllers::assets::invalidate_asset_gate(&st, old_hash).await;
    }

    let team_id = ctx.participation.team_id;
    let game_title = ctx.game.title.clone();

    // The FK swap and both refcount changes are already committed. Only then
    // touch physical storage, after a fresh hash lookup protects a blob that a
    // concurrent replica has reacquired.
    if let Some(old_hash) = publication.deleted_hash {
        if let Err(error) = crate::services::blob_refs::purge_if_unreferenced(
            st.pg(),
            st.storage.as_ref(),
            &old_hash,
        )
        .await
        {
            tracing::warn!(%error, hash = %old_hash, "writeup blob purge failed");
        }
    }

    let team_name = team::Entity::find_by_id(team_id)
        .one(&st.db)
        .await
        .ok()
        .flatten()
        .map(|t| t.name)
        .unwrap_or_default();
    crate::services::audit::info(
        &st,
        "GameController",
        Some(user.name.clone()),
        None,
        format!("{team_name} successfully submitted {game_title} Write-Up"),
    )
    .await;
    Ok(StatusCode::OK)
}
