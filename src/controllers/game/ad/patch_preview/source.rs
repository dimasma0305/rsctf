use super::*;
use crate::services::ad::patches::activity::{published_source, ChallengeId, PublishedSource};
use crate::services::ad::patches::restore::{blob_sizes, restore, Source, BATCH_BYTES};
use axum::extract::Query;

#[derive(serde::Deserialize)]
pub(crate) struct Version {
    commit: String,
}

pub async fn download(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge, revision)): Path<(i32, i32, i32)>,
    Query(version): Query<Version>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    export(
        &st,
        who,
        challenge,
        Selection::Private(revision, version.commit),
    )
    .await
}

pub async fn published(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge, id)): Path<(i32, i32, uuid::Uuid)>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    export(&st, who, challenge, Selection::Published(id)).await
}

enum Selection {
    Private(i32, String),
    Published(uuid::Uuid),
}

async fn export(
    st: &SharedState,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
    selection: Selection,
) -> AppResult<Response> {
    let (mut roster, viewer, starter) = lock_source(st.pg(), who, challenge).await?;
    let starter = starter.ok_or_else(missing)?;
    let (selected, publication, filename) = match selection {
        Selection::Private(revision, commit_id) => (
            PublishedSource {
                service_id: viewer,
                revision,
                commit_id,
            },
            None,
            format!("patch-revision-{revision}.zip"),
        ),
        Selection::Published(id) => (
            published_source(roster.transaction_mut(), who, ChallengeId(challenge), id).await?,
            Some(id),
            format!("team-patch-{id}.zip"),
        ),
    };
    let service = selected.service_id;
    // Bound manifest work before reading it. The larger export allocation is
    // weighted below using metadata only, before fetching any source payload.
    let small = crate::utils::upload::reserve_buffered(16 * 1024 * 1024)?;
    let (tree_id, record) = sqlx::query_as::<_,(String,String)>(r#"SELECT t.tree_id,t.manifest
        FROM "AdPatchRevisions" r JOIN "AdPatchSourceTrees" t USING (service_id,tree_id)
        WHERE r.service_id=$1 AND r.revision=$2 AND r.commit_id=$3 AND octet_length(t.manifest)<=4194304"#)
        .bind(service).bind(selected.revision).bind(&selected.commit_id).fetch_optional(&mut **roster.transaction_mut()).await
        .map_err(|e| AppError::internal(e.to_string()))?.ok_or_else(|| AppError::not_found("Private revision not found"))?;
    roster.release().await?;
    let (manifest, ids, small) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let manifest = PatchManifest::from_record(&record)?;
        let ids = manifest.blob_ids();
        Ok((manifest, ids, small))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let sizes = blob_sizes(st.pg(), service, ids).await?;
    let largest = sizes.iter().map(|(_, n)| *n as usize).max().unwrap_or(0);
    let bytes = 16 * 1024 * 1024 + 2 * largest.max(BATCH_BYTES).max(starter.archive_bytes as usize);
    let permit = match st
        .bulk_export_admission
        .try_acquire(Arc::clone(&st.cache), bytes)
        .await
    {
        Ok(permit) => Arc::new(permit),
        Err(_) => return Ok(bulk_export::overload_response()),
    };
    drop(small);
    let original = load(st.pg(), challenge, &starter).await?;
    let original_id = starter.tree_id.clone();
    let file = restore(
        st.pg(),
        service,
        Source {
            manifest,
            tree_id,
            original,
            original_id,
        },
        sizes,
        permit.clone(),
    )
    .await?;
    let (mut roster, current, current_starter) = lock_source(st.pg(), who, challenge).await?;
    if current != viewer || current_starter.as_ref() != Some(&starter) {
        return Err(AppError::conflict(
            "The hosted service changed. Reopen the challenge.",
        ));
    }
    if let Some(id) = publication {
        let confirmed =
            published_source(roster.transaction_mut(), who, ChallengeId(challenge), id).await?;
        if confirmed != selected {
            return Err(AppError::not_found("Published ZIP unavailable"));
        }
    }
    roster.release().await?;
    let stream = tokio_util::io::ReaderStream::new(tokio::fs::File::from_std(file));
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        bulk_export::permitted_stream_body(stream, permit),
    )
        .into_response())
}
