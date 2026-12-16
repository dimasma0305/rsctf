//! Private, durable source history. Saving a revision never changes a running service.
use super::*;
use crate::services::ad::patches::{
    history::{save_on, Revision},
    revisions::SourceTree,
};
use crate::utils::single_flight::try_acquire_transaction_advisory_lock;
use axum::extract::Query;
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Page {
    before: Option<i32>,
}

pub(super) fn db_error(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

pub async fn list(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    Query(page): Query<Page>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, starter) = lock_source(st.pg(), who, challenge).await?;
    starter.ok_or_else(missing)?;
    let rows = sqlx::query_as::<_, Revision>(r#"SELECT revision, commit_id, parent_id, tree_id, created_at
        FROM "AdPatchRevisions" WHERE service_id=$1 AND revision < $2 ORDER BY revision DESC LIMIT 50"#)
        .bind(service).bind(page.before.unwrap_or(i32::MAX))
        .fetch_all(&mut **roster.transaction_mut()).await.map_err(db_error)?;
    roster.release().await?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(rows)).into_response())
}

pub async fn save(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    request: Request,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (roster, initial_service, starter) = lock_source(st.pg(), who, challenge).await?;
    let starter = starter.ok_or_else(missing)?;
    roster.release().await?;
    let expected_service = request
        .headers()
        .get("x-rsctf-expected-service")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i32>().ok())
        .ok_or_else(|| AppError::bad_request("Send the hosted team service ID"))?;
    if expected_service != initial_service {
        return Err(AppError::conflict(
            "The hosted service changed. Reopen the challenge.",
        ));
    }
    let expected = request
        .headers()
        .get("x-rsctf-expected-revision")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|r| (0..=4096).contains(r))
        .ok_or_else(|| {
            AppError::bad_request("Send the last seen revision number, or 0 for the first revision")
        })?;
    let (candidate, permit) = read_patch_zip(request, starter.archive_bytes as usize).await?;
    let (original, sources) = sqlx::query_as::<_, (Vec<u8>,sqlx::types::Json<Vec<crate::services::ad::patches::ssh_sources::SshSource>>)>(
        r#"SELECT archive,ssh_sources FROM "AdPatchStarters" WHERE challenge_id=$1 AND tree_id=$2 AND archive_bytes=$3"#,
    ).bind(challenge).bind(&starter.tree_id).bind(starter.archive_bytes)
        .fetch_optional(st.pg()).await.map_err(db_error)?.ok_or_else(missing)?;
    let (tree, _permit) = tokio::task::spawn_blocking(move || {
        SourceTree::prepare(&original, candidate, &sources).map(|tree| (tree, permit))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .map_err(|e| AppError::bad_request(e.to_string()))?;
    let (mut roster, service, current_starter) = lock_source(st.pg(), who, challenge).await?;
    if service != initial_service || current_starter.as_ref() != Some(&starter) {
        return Err(AppError::conflict(
            "Service or starter changed. Reopen the challenge.",
        ));
    }
    let tx = roster.transaction_mut();
    if !try_acquire_transaction_advisory_lock(tx, &format!("ad-patch-history:{service}")).await? {
        return Err(AppError::overloaded(
            "Another teammate is saving a revision. Retry shortly.",
            1,
        ));
    }
    let allowed = crate::services::ad::patches::edit_policy::allows(tx, challenge, &tree.manifest)
        .await
        .map_err(db_error)?;
    if !allowed {
        return Err(AppError::bad_request(
            "The patch violates the challenge's file or executable permission rules",
        ));
    }
    let revision = save_on(tx, who, service, &starter.tree_id, expected, tree).await?;
    crate::services::ad::patches::builds::enqueue(tx, service, revision.revision)
        .await
        .map_err(db_error)?;
    roster.release().await?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(revision),
    )
        .into_response())
}

pub async fn changes(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge, revision)): Path<(i32, i32, i32)>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, starter) = lock_source(st.pg(), who, challenge).await?;
    let starter = starter.ok_or_else(missing)?;
    let original_bytes = if revision == 1 {
        starter.archive_bytes as usize
    } else {
        0
    };
    let permit = crate::utils::upload::reserve_buffered(16 * 1024 * 1024 + 3 * original_bytes)?;
    let (current, previous) = sqlx::query_as::<_, (String, Option<String>)>(
        r#"SELECT t.manifest, pt.manifest FROM "AdPatchRevisions" r
        JOIN "AdPatchSourceTrees" t USING (service_id,tree_id)
        LEFT JOIN "AdPatchRevisions" p ON p.service_id=r.service_id AND p.revision=r.revision-1
        LEFT JOIN "AdPatchSourceTrees" pt ON pt.service_id=p.service_id AND pt.tree_id=p.tree_id
        WHERE r.service_id=$1 AND r.revision=$2"#,
    )
    .bind(service)
    .bind(revision)
    .fetch_optional(&mut **roster.transaction_mut())
    .await
    .map_err(db_error)?
    .ok_or_else(|| AppError::not_found("Private revision not found"))?;
    roster.release().await?;
    let original = if revision == 1 {
        Some(load(st.pg(), challenge, &starter).await?)
    } else {
        None
    };
    let changes = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let _permit = permit;
        let baseline = match (previous, original) {
            (Some(prev), None) => PatchManifest::from_record(&prev)?,
            (None, Some(zip)) => PatchManifest::from_zip(&zip).map_err(anyhow::Error::msg)?,
            _ => anyhow::bail!("missing private revision parent"),
        };
        Ok(PatchManifest::from_record(&current)?.changes_from(&baseline))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let (roster, current_service, current_starter) = lock_source(st.pg(), who, challenge).await?;
    if service != current_service || Some(&starter) != current_starter.as_ref() {
        return Err(AppError::conflict(
            "Service or starter changed. Reopen the challenge.",
        ));
    }
    roster.release().await?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(changes),
    )
        .into_response())
}
