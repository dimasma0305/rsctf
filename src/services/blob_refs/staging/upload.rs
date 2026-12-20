//! Shared admission and ownership fencing for in-memory and streaming uploads.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::*;

/// Persist intent, perform immutable storage without a DB/domain lock, then
/// publish a recoverable ready stage. Exact operation replays never store twice.
pub(crate) async fn stage_blob(
    pool: &PgPool,
    storage: &dyn BlobStorage,
    operation_id: Uuid,
    owner_scope: &str,
    owner_user_id: Option<Uuid>,
    name: &str,
    bytes: &[u8],
) -> AppResult<StagedBlob> {
    let size =
        i64::try_from(bytes.len()).map_err(|_| AppError::payload_too_large("Blob is too large"))?;
    if size <= 0 {
        return Err(AppError::bad_request("File is empty"));
    }
    let hash = sha256_hex(bytes);
    store(
        pool,
        operation_id,
        owner_scope,
        owner_user_id,
        StoredBlob {
            hash,
            size,
            name: name.to_string(),
        },
        storage.store(name, bytes),
    )
    .await
}

/// Called only after the final close, with an admitted file handle and a
/// content identity obtained from that handle. Never persist a capture path.
pub(crate) async fn stage_capture(
    pool: &PgPool,
    storage: &dyn BlobStorage,
    operation_id: Uuid,
    owner_scope: &str,
    input: crate::storage::FileUpload,
) -> AppResult<StagedBlob> {
    const NAME: &str = "capture.pcap";
    let expected = StoredBlob {
        hash: input.hash.clone(),
        size: input.size as i64,
        name: NAME.to_string(),
    };
    store(pool, operation_id, owner_scope, None, expected, async {
        storage
            .store_prepared(NAME, input)
            .await
            .map_err(|_| AppError::unavailable("Capture upload failed"))
    })
    .await
}

async fn store(
    pool: &PgPool,
    operation_id: Uuid,
    owner_scope: &str,
    owner_user_id: Option<Uuid>,
    expected: StoredBlob,
    upload: impl std::future::Future<Output = AppResult<StoredBlob>>,
) -> AppResult<StagedBlob> {
    let StoredBlob { hash, size, name } = expected;
    let name = name.as_str();
    match claim_stage(
        pool,
        operation_id,
        owner_scope,
        owner_user_id,
        &hash,
        name,
        size,
    )
    .await?
    {
        Claim::Recovered(staged) => return Ok(staged),
        Claim::Store => {}
    }

    let permit = match STORE_ADMISSION.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            mark_failed(pool, operation_id, "Local blob storage capacity is busy").await;
            return Err(AppError::overloaded(
                "Local blob storage capacity is busy",
                2,
            ));
        }
    };
    let stored = tokio::time::timeout(STORE_DEADLINE, upload).await;
    drop(permit);
    let blob = match stored {
        Ok(Ok(blob)) if blob.hash == hash && blob.size == size => blob,
        Ok(Ok(_)) => {
            let message = "blob storage returned metadata that does not match its content";
            mark_failed(pool, operation_id, message).await;
            return Err(AppError::internal(message));
        }
        Ok(Err(error)) => {
            mark_failed(pool, operation_id, &error.to_string()).await;
            return Err(error);
        }
        Err(_) => {
            let message = "Blob storage timed out";
            mark_failed(pool, operation_id, message).await;
            return Err(AppError::overloaded(message, 2));
        }
    };

    let mut ready_tx = crate::utils::database::begin_sqlx_transaction(pool)
        .await
        .map_err(database_error)?;
    lock_hash(&mut ready_tx, &hash)
        .await
        .map_err(database_error)?;
    let deletion_active: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(
               SELECT 1 FROM "BlobDeletionOperations"
                WHERE content_hash = $1 AND state = 'Deleting'
                  AND lease_expires_at_utc > clock_timestamp()
           )"#,
    )
    .bind(&hash)
    .fetch_one(&mut *ready_tx)
    .await
    .map_err(database_error)?;
    if deletion_active {
        ready_tx.rollback().await.map_err(database_error)?;
        mark_failed(pool, operation_id, "Blob deletion won the publication race").await;
        return Err(AppError::overloaded(
            "This blob is being reclaimed; retry in a moment",
            2,
        ));
    }
    sqlx::query(
        r#"INSERT INTO "Files" (hash, upload_time_utc, file_size, name, reference_count)
           VALUES ($1, clock_timestamp(), $2, $3, 0)
           ON CONFLICT (hash) DO UPDATE
              SET file_size = EXCLUDED.file_size,
                  name = CASE WHEN $4 THEN "Files".name ELSE EXCLUDED.name END"#,
    )
    .bind(&hash)
    .bind(size)
    .bind(name)
    .bind(owner_scope.starts_with("capture:"))
    .execute(&mut *ready_tx)
    .await
    .map_err(database_error)?;
    let updated = sqlx::query(
        r#"UPDATE "BlobStagingOperations"
              SET state = 'Ready', lease_expires_at_utc = clock_timestamp() + interval '15 minutes'
            WHERE operation_id = $1 AND state = 'Storing' AND content_hash = $2"#,
    )
    .bind(operation_id)
    .bind(&hash)
    .execute(&mut *ready_tx)
    .await
    .map_err(database_error)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("Blob staging ownership changed"));
    }
    ready_tx.commit().await.map_err(database_error)?;
    Ok(StagedBlob {
        operation_id,
        owner_scope: owner_scope.to_string(),
        owner_user_id,
        blob,
    })
}
