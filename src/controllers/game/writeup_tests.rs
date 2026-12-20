//! Exercise the real multipart boundary and durable writeup receipt using an isolated event.
use super::super::ai_chats::tests::{fixture, Fixture};
use super::*;
use crate::utils::upload::OPERATION_ID_HEADER;
use axum::extract::FromRequest;

const PDF: &[u8] =
    include_bytes!("../../services/agent_artifacts/fixtures/chrome-writeup-clean.pdf");

async fn send(f: &Fixture, operation: Uuid, bytes: &[u8]) -> AppResult<StatusCode> {
    send_as(f, &f.alice, operation, bytes).await
}

async fn send_as(
    f: &Fixture,
    user: &CurrentUser,
    operation: Uuid,
    bytes: &[u8],
) -> AppResult<StatusCode> {
    let mut payload = b"--rsctf-writeup\r\nContent-Disposition: form-data; name=\"file\"; filename=\"report.pdf\"\r\nContent-Type: application/pdf\r\n\r\n".to_vec();
    payload.extend_from_slice(bytes);
    payload.extend_from_slice(b"\r\n--rsctf-writeup--\r\n");
    let request = axum::http::Request::builder()
        .header(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=rsctf-writeup",
        )
        .header(OPERATION_ID_HEADER, operation.to_string())
        .body(Body::from(payload))
        .unwrap();
    let headers = request.headers().clone();
    let multipart = Multipart::from_request(request, &()).await.unwrap();
    submit_writeup(
        State(f.st.clone()),
        user.clone(),
        headers,
        Path(f.open_game),
        multipart,
    )
    .await
}

async fn read(f: &Fixture, user: &CurrentUser) -> AppResult<BasicWriteupInfoModel> {
    get_writeup(State(f.st.clone()), user.clone(), Path(f.open_game))
        .await
        .map(|reply| reply.data)
}

#[test]
fn writeup_status_never_borrows_another_owners_name() {
    let id = Uuid::new_v4();
    let name = format!("Writeup-42-123-{id}.pdf");
    assert_eq!(writeup_display_name(42, 123, &name), name);
    assert_eq!(writeup_display_name(42, 12, &name), "Writeup-42-12.pdf");
    assert_eq!(writeup_display_name(14, 123, &name), "Writeup-14-123.pdf");
    assert_eq!(
        writeup_display_name(42, 123, "other.pdf"),
        "Writeup-42-123.pdf"
    );
}

async fn submission_counts(f: &Fixture) -> sqlx::Result<(i64, i64, i64, i64)> {
    let hash = crate::utils::codec::sha256_hex(PDF);
    sqlx::query_as(
        r#"SELECT file.reference_count::bigint,
            (SELECT count(*) FROM "Participations" WHERE game_id=$1 AND writeup_id=file.id),
            (SELECT count(*) FROM "BlobStagingOperations"
                WHERE owner_user_id=$2 AND content_hash=file.hash AND state='Published'),
            (SELECT count(*) FROM "Logs" WHERE logger='GameController' AND user_name=$4
                AND message LIKE '%successfully submitted % Write-Up')
           FROM "Files" file WHERE file.hash=$3"#,
    )
    .bind(f.open_game)
    .bind(f.alice.id)
    .bind(hash)
    .bind(&f.alice.name)
    .fetch_one(&f.pool)
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn writeup_lost_reply_reuses_one_published_reference(
) -> Result<(), Box<dyn std::error::Error>> {
    let f = fixture().await;
    sqlx::query(r#"UPDATE "Games" SET writeup_required = TRUE WHERE id = $1"#)
        .bind(f.open_game)
        .execute(&f.pool)
        .await?;
    super::super::scoreboard_board::invalidate_game_row_cache(f.open_game);
    let operation = Uuid::new_v4();
    assert!(!read(&f, &f.alice).await?.submitted);

    // The first request commits but the client loses its reply.
    assert_eq!(send(&f, operation, PDF).await?, StatusCode::OK);
    let first = read(&f, &f.alice).await?;
    assert!(first.submitted);
    assert!(first.name.ends_with(&format!("-{operation}.pdf")));
    assert_eq!(first.file_size, i64::try_from(PDF.len())?);
    assert!(!read(&f, &f.bob).await?.submitted);
    assert!(read(&f, &f.pending).await.is_err());
    assert!(read(&f, &f.outsider).await.is_err());

    assert_eq!(submission_counts(&f).await?, (1, 1, 1, 1));
    // Hold admission on a separate connection so the race is deterministic.
    // A fresh upload still needs capacity. Both published replays must succeed.
    let mut busy = f.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('rsctf:blob-stage-admission', 0))")
        .execute(&mut *busy)
        .await?;
    assert!(matches!(
        send(&f, Uuid::new_v4(), PDF).await,
        Err(AppError::RetryableUnavailable { retry_after: 1, .. })
    ));
    // Queue both retries behind a reader. If both take a shared participation
    // lock before requesting an update, releasing the reader causes a deadlock.
    let mut reader = f.pool.begin().await?;
    let pid: i32 = sqlx::query_scalar(
        r#"SELECT pg_backend_pid() FROM "Participations" WHERE game_id=$1 FOR SHARE"#,
    )
    .bind(f.open_game)
    .fetch_one(&mut *reader)
    .await?;
    let release_reader = async {
        let waiting = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                // PostgreSQL may queue the second update behind the first.
                let queued: bool = sqlx::query_scalar(
                    r#"WITH waits AS (
                         SELECT pid, pg_blocking_pids(pid) AS blockers
                           FROM pg_stat_activity
                          WHERE datname=current_database() AND wait_event_type='Lock'
                       )
                       SELECT count(*) >= 2 FROM waits
                        WHERE $1=ANY(blockers) OR blockers &&
                          ARRAY(SELECT pid FROM waits WHERE $1=ANY(blockers))"#,
                )
                .bind(pid)
                .fetch_one(&f.admin_pool)
                .await?;
                if queued {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
        reader.rollback().await?;
        waiting??;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (first_retry, second_retry, released) = tokio::join!(
        send(&f, operation, PDF),
        send(&f, operation, PDF),
        release_reader
    );
    released?;
    assert_eq!(first_retry?, StatusCode::OK);
    assert_eq!(second_retry?, StatusCode::OK);
    assert!(matches!(
        send(&f, operation, b"%PDF-1.7\ndifferent\n%%EOF").await,
        Err(AppError::Conflict(_))
    ));
    busy.rollback().await?;
    let saved = read(&f, &f.alice).await?;
    assert!(saved.submitted);
    assert_eq!(saved.name, first.name);
    assert_eq!(saved.file_size, first.file_size);
    assert_eq!(submission_counts(&f).await?, (1, 1, 1, 1));
    // A deliberate resubmission of the same PDF gets its own receipt and
    // audit entry without acquiring a second reference to the same blob.
    let resubmit = Uuid::new_v4();
    assert_eq!(send(&f, resubmit, PDF).await?, StatusCode::OK);
    assert_eq!(send(&f, resubmit, PDF).await?, StatusCode::OK);
    assert_eq!(submission_counts(&f).await?, (1, 1, 2, 2));
    let hash = crate::utils::codec::sha256_hex(PDF);
    assert_eq!(f.st.storage.load_bounded(&hash, PDF.len()).await?, PDF);

    // The second team independently submits the same PDF. A shared storage
    // record must not make the first team's filename their submission status.
    assert_eq!(
        send_as(&f, &f.bob, Uuid::new_v4(), PDF).await?,
        StatusCode::OK
    );
    let other = read(&f, &f.bob).await?;
    assert!(other.submitted);
    assert_ne!(other.name, saved.name);
    assert!(!other.name.contains(&operation.to_string()));
    assert_eq!(submission_counts(&f).await?, (2, 2, 2, 2));

    // The original bytes remain live for Bob. A delayed retry by Alice must
    // still be unable to replace the newer PDF submitted by her team.
    let replacement = Uuid::new_v4();
    let mut updated = PDF.to_vec();
    updated.push(b'\n');
    assert_eq!(send(&f, replacement, &updated).await?, StatusCode::OK);
    assert!(matches!(
        send(&f, operation, PDF).await,
        Err(AppError::Conflict(_))
    ));
    let latest = read(&f, &f.alice).await?;
    assert!(latest.name.ends_with(&format!("-{replacement}.pdf")));
    assert_eq!(latest.file_size, i64::try_from(updated.len())?);
    assert_eq!(read(&f, &f.bob).await?.name, other.name);
    assert_eq!(submission_counts(&f).await?, (1, 1, 2, 3));
    f.teardown().await;
    Ok(())
}
