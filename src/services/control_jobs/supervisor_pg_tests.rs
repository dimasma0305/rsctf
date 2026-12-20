use super::*;

async fn fixture() -> crate::utils::test_database::TestDatabase {
    let db = crate::utils::test_database::TestDatabase::new("control_lanes").await;
    sqlx::raw_sql(
        r#"CREATE TABLE "Games" (id INTEGER PRIMARY KEY);
        CREATE TABLE "GameChallenges" (id INTEGER PRIMARY KEY);
        CREATE TABLE "Participations" (id INTEGER PRIMARY KEY);
        CREATE TABLE "TrafficCaptureReconcileRequests" (generation BIGINT PRIMARY KEY, succeeded BOOLEAN);
        INSERT INTO "Games" VALUES (1), (2);"#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::raw_sql(crate::migrations::CONTROL_JOBS_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::raw_sql(crate::migrations::CONTROL_JOB_CANCELLATION_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    db
}

async fn queue(pool: &sqlx::PgPool, kind: ControlJobKind, game: i32) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobs"
        (id, kind, scope_key, game_id, operation_id, fingerprint, input)
        VALUES ($1, $2, $3, $4, $1, $5, '{}')"#,
    )
    .bind(id)
    .bind(kind.as_str())
    .bind(id.to_string())
    .bind(game)
    .bind("a".repeat(64))
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn rollback(
    pool: &sqlx::PgPool,
    service: i32,
    operation: Uuid,
) -> AppResult<ControlJobModel> {
    let input = serde_json::json!({
        "serviceId": service, "participationId": 21, "playerPolicy": true,
        "expectedBackendId": "original", "previousImageRef": "previous"
    });
    enqueue(
        pool,
        ControlJobKind::AdRollback,
        &format!("ad-service:{service}"),
        1,
        None,
        operation,
        &fingerprint(&input)?,
        input,
    )
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn rollback_waits_for_team_capacity_and_replays_only_the_original_job() {
    let db = fixture().await;
    for service in [41, 42] {
        rollback(&db.pool, service, Uuid::new_v4()).await.unwrap();
    }
    let first = claim_next(
        &db.pool,
        ControlJobKind::AdRollback,
        Duration::from_secs(90),
    )
    .await
    .unwrap()
    .unwrap();
    let operation = Uuid::new_v4();
    let pool = db.pool.clone();
    let third = rollback(&pool, 43, operation);
    tokio::pin!(third);
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut third)
        .await
        .is_err());
    assert!(get_by_operation(&db.pool, operation)
        .await
        .unwrap()
        .is_none());
    assert!(complete(
        &db.pool,
        first.model.id,
        first.lease_token,
        first.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    let admitted = third.await.unwrap();
    assert_eq!(admitted.scope_key, "ad-service:43");
    assert_eq!(admitted.operation_id, operation);
    assert_eq!(
        rollback(&db.pool, 43, operation).await.unwrap().id,
        admitted.id
    );
    assert!(matches!(
        rollback(&db.pool, 44, operation).await,
        Err(AppError::Conflict(_))
    ));
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn rollback_retains_backpressure_when_team_stays_full() {
    let db = fixture().await;
    for service in [41, 42] {
        rollback(&db.pool, service, Uuid::new_v4()).await.unwrap();
    }
    let operation = Uuid::new_v4();
    let result = tokio::time::timeout(Duration::from_secs(15), rollback(&db.pool, 43, operation))
        .await
        .expect("rollback admission must stop retrying");
    assert!(matches!(
        result,
        Err(AppError::RetryableUnavailable { retry_after: 2, .. })
    ));
    assert!(get_by_operation(&db.pool, operation)
        .await
        .unwrap()
        .is_none());
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn rollback_retries_short_admission_contention_across_services() {
    let db = fixture().await;
    let mut owner = db.pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMISSION_LOCK_KEY)
        .execute(&mut *owner)
        .await
        .unwrap();
    let release = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        owner.rollback().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(
        rollback(&db.pool, 41, Uuid::new_v4()),
        rollback(&db.pool, 42, Uuid::new_v4()),
        release
    );
    assert_ne!(first.unwrap().id, second.unwrap().id);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn simultaneous_admin_resets_wait_for_admission_and_reuse_the_original_operation() {
    let db = fixture().await;
    let reset = |service: i32, operation: Uuid| {
        let pool = db.pool.clone();
        async move {
            let input = serde_json::json!({
                "serviceId": service, "participationId": 21, "playerPolicy": false,
                "expectedBackendId": format!("original-{service}")
            });
            enqueue(
                &pool,
                ControlJobKind::AdReset,
                &format!("ad-service:{service}"),
                1,
                None,
                operation,
                &fingerprint(&input)?,
                input,
            )
            .await
        }
    };
    let mut owner = db.pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMISSION_LOCK_KEY)
        .execute(&mut *owner)
        .await
        .unwrap();
    let release = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        owner.rollback().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(
        reset(41, Uuid::new_v4()),
        reset(42, Uuid::new_v4()),
        release
    );
    assert_ne!(first.unwrap().id, second.unwrap().id);
    let operation = Uuid::new_v4();
    let third = reset(43, operation);
    tokio::pin!(third);
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut third)
        .await
        .is_err());
    assert!(get_by_operation(&db.pool, operation)
        .await
        .unwrap()
        .is_none());
    let job = claim_next(&db.pool, ControlJobKind::AdReset, Duration::from_secs(90))
        .await
        .unwrap()
        .unwrap();
    assert!(complete(
        &db.pool,
        job.model.id,
        job.lease_token,
        job.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    let admitted = third.await.unwrap();
    assert_eq!(admitted.scope_key, "ad-service:43");
    assert_eq!(admitted.operation_id, operation);
    assert_eq!(reset(43, operation).await.unwrap().id, admitted.id);
    assert!(matches!(
        reset(44, operation).await,
        Err(AppError::Conflict(_))
    ));
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn simultaneous_activations_wait_for_capacity_and_keep_the_selected_build() {
    let db = fixture().await;
    let activate = |service: i32, operation: Uuid, attempt: Uuid| {
        let pool = db.pool.clone();
        async move {
            let input = serde_json::json!({
                "serviceId": service, "participationId": 21, "playerPolicy": true,
                "candidateRevision": 3, "candidateAttempt": attempt,
            });
            enqueue(
                &pool,
                ControlJobKind::AdActivate,
                &format!("ad-service:{service}"),
                1,
                None,
                operation,
                &fingerprint(&input)?,
                input,
            )
            .await
        }
    };
    let mut owner = db.pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ADMISSION_LOCK_KEY)
        .execute(&mut *owner)
        .await
        .unwrap();
    let (one, two, ()) = tokio::join!(
        activate(41, Uuid::new_v4(), Uuid::new_v4()),
        activate(42, Uuid::new_v4(), Uuid::new_v4()),
        async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            owner.rollback().await.unwrap();
        }
    );
    assert_ne!(one.unwrap().id, two.unwrap().id);
    let first = claim_next(
        &db.pool,
        ControlJobKind::AdActivate,
        Duration::from_secs(90),
    )
    .await
    .unwrap()
    .unwrap();
    let operation = Uuid::new_v4();
    let attempt = Uuid::new_v4();
    let third = activate(43, operation, attempt);
    tokio::pin!(third);
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut third)
        .await
        .is_err());
    assert!(get_by_operation(&db.pool, operation)
        .await
        .unwrap()
        .is_none());
    assert!(complete(
        &db.pool,
        first.model.id,
        first.lease_token,
        first.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    let job = third.await.unwrap();
    assert_eq!(job.scope_key, "ad-service:43");
    assert_eq!(job.operation_id, operation);
    assert_eq!(activate(43, operation, attempt).await.unwrap().id, job.id);
    assert!(matches!(
        activate(43, operation, Uuid::new_v4()).await,
        Err(AppError::Conflict(_))
    ));
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn duplicate_activation_waits_for_the_original_commit() {
    let db = fixture().await;
    // Hold the admission transaction past the ordinary busy retry window.
    // The operation is not visible to a second connection until commit.
    sqlx::raw_sql(
        r#"CREATE FUNCTION slow_activation() RETURNS trigger LANGUAGE plpgsql AS $$
           BEGIN
             PERFORM pg_sleep(0.2);
             RETURN NEW;
           END $$;
           CREATE TRIGGER slow_activation BEFORE INSERT ON "ControlPlaneJobOperations"
             FOR EACH ROW EXECUTE FUNCTION slow_activation();"#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let operation = Uuid::new_v4();
    let activate = |fingerprint| {
        enqueue(
            &db.pool,
            ControlJobKind::AdActivate,
            "ad-service:41",
            1,
            None,
            operation,
            fingerprint,
            serde_json::json!({"serviceId":41,"participationId":21}),
        )
    };
    let fingerprint = "a".repeat(64);
    let (first, duplicate) = tokio::join!(activate(&fingerprint), activate(&fingerprint));
    let first = first.unwrap();
    assert_eq!(duplicate.unwrap().id, first.id);
    assert_eq!(first.operation_id, operation);
    assert!(matches!(
        activate(&"b".repeat(64)).await,
        Err(AppError::Conflict(_))
    ));
    let count: i64 = sqlx::query_scalar(r#"SELECT count(*) FROM "ControlPlaneJobs""#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn error_inbox_job_reference_survives_claim_and_idempotent_retry() {
    use crate::services::error_inbox::capture::{RequestContext, REQUEST};
    let db = fixture().await;
    let reference = Uuid::new_v4();
    let operation = Uuid::new_v4();
    let request = || {
        super::super::enqueue(
            &db.pool,
            ControlJobKind::BuildBatch,
            "error-inbox-job",
            1,
            None,
            operation,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            serde_json::json!({}),
        )
    };
    let first = REQUEST
        .scope(
            RequestContext {
                id: reference,
                route: "/fixture".into(),
                session: Some("pseudonymous-session".into()),
            },
            request(),
        )
        .await
        .unwrap();
    let second = REQUEST
        .scope(
            RequestContext {
                id: Uuid::new_v4(),
                route: "/fixture".into(),
                session: Some("different-session".into()),
            },
            request(),
        )
        .await
        .unwrap();
    assert_eq!(first.id, second.id);
    let claimed = claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(claimed.error_request_id, Some(reference));
    assert_eq!(
        claimed.error_session_hash.as_deref(),
        Some("pseudonymous-session")
    );
    let wire = serde_json::to_string(&claimed.model).unwrap();
    assert!(!wire.contains("pseudonymous-session"));
    assert!(!wire.contains("errorSession"));
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn capture_stop_fences_gameplay_without_blocking_other_lanes() {
    let db = fixture().await;
    let pool = &db.pool;
    let reset = queue(pool, ControlJobKind::AdReset, 1).await;
    sqlx::raw_sql(
        r#"INSERT INTO "TrafficCaptureReconcileRequests" VALUES (42, NULL);
           UPDATE "ControlPlaneJobs" SET input = '{"captureStopGeneration":42}' WHERE kind = 'AdReset';"#,
    )
    .execute(pool)
    .await
    .unwrap();
    let claim = |kind| claim_next(pool, kind, Duration::from_secs(30));
    assert!(claim(ControlJobKind::AdReset).await.unwrap().is_none());
    let mut owner = pool.begin().await.unwrap();
    sqlx::query(r#"LOCK TABLE "TrafficCaptureReconcileRequests" IN ACCESS EXCLUSIVE MODE"#)
        .execute(&mut *owner)
        .await
        .unwrap();
    for kind in [
        ControlJobKind::ImagePreflight,
        ControlJobKind::VariantGeneration,
    ] {
        let id = queue(pool, kind, 1).await;
        let job = tokio::time::timeout(Duration::from_secs(2), claim(kind))
            .await
            .expect("non-gameplay claim waited for capture")
            .unwrap()
            .unwrap();
        assert_eq!(job.model.id, id);
    }
    sqlx::query(
        r#"UPDATE "TrafficCaptureReconcileRequests" SET succeeded = TRUE WHERE generation = 42"#,
    )
    .execute(&mut *owner)
    .await
    .unwrap();
    owner.commit().await.unwrap();
    let job = claim(ControlJobKind::AdReset).await.unwrap().unwrap();
    assert_eq!(job.model.id, reset);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL; run database regressions serially"]
async fn empty_polls_skip_transactions_without_hiding_new_or_expired_work() {
    fn transactions() -> u64 {
        crate::services::observability::render(0, 0)
            .lines()
            .find_map(|line| line.strip_prefix("rsctf_transaction_acquire_seconds_count "))
            .unwrap()
            .parse()
            .unwrap()
    }
    let db = fixture().await;
    let before = transactions();
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30)
    )
    .await
    .unwrap()
    .is_none());
    assert_eq!(
        transactions(),
        before,
        "empty polls must not open a transaction"
    );
    // Another kind's queued work must not trigger this worker's admission path.
    queue(&db.pool, ControlJobKind::AdReset, 2).await;
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30)
    )
    .await
    .unwrap()
    .is_none());
    assert_eq!(transactions(), before);
    let id = queue(&db.pool, ControlJobKind::BuildBatch, 1).await;
    let first = claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        first.model.id, id,
        "an empty poll must not cache queue absence"
    );
    let claimed = transactions();
    assert_eq!(claimed, before + 1);
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30)
    )
    .await
    .unwrap()
    .is_none());
    assert_eq!(
        transactions(),
        claimed,
        "live leases are not available work"
    );
    sqlx::query(r#"UPDATE "ControlPlaneJobs" SET lease_expires_at_utc = clock_timestamp() - interval '1 second' WHERE id = $1"#)
        .bind(id).execute(&db.pool).await.unwrap();
    let second = claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(second.model.id, id);
    assert_ne!(second.lease_token, first.lease_token);
    assert!(!complete(
        &db.pool,
        id,
        first.lease_token,
        first.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    assert!(complete(
        &db.pool,
        id,
        second.lease_token,
        second.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    let completed = transactions();
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(30)
    )
    .await
    .unwrap()
    .is_none());
    assert_eq!(
        transactions(),
        completed,
        "terminal jobs must not open admission transactions"
    );
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn replicas_share_lane_limits_while_gameplay_progresses() {
    let db = fixture().await;
    for _ in 0..10 {
        queue(&db.pool, ControlJobKind::BuildBatch, 1).await;
    }
    let mut replicas = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let pool = db.pool.clone();
        replicas.spawn(async move {
            claim_next(&pool, ControlJobKind::BuildBatch, Duration::from_secs(900))
                .await
                .unwrap()
        });
    }
    let mut builds = Vec::new();
    while let Some(result) = replicas.join_next().await {
        if let Some(job) = result.unwrap() {
            builds.push(job);
        }
    }
    // Admission uses a nonblocking transaction lock. A colliding poll may
    // defer; fill the remaining slot as subsequent owner polls would.
    while builds.len() < 2 {
        builds.push(
            claim_next(
                &db.pool,
                ControlJobKind::BuildBatch,
                Duration::from_secs(900),
            )
            .await
            .unwrap()
            .unwrap(),
        );
    }
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(900)
    )
    .await
    .unwrap()
    .is_none());
    let reset = queue(&db.pool, ControlJobKind::AdReset, 2).await;
    let recovery = claim_next(&db.pool, ControlJobKind::AdReset, Duration::from_secs(900))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        recovery.model.id, reset,
        "two running builds must not block another game's reset"
    );
    assert!(complete(
        &db.pool,
        reset,
        recovery.lease_token,
        recovery.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "ControlPlaneJobs" WHERE status = 1"#)
            .fetch_one(&db.pool)
            .await
            .unwrap(),
        2
    );
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn shutdown_releases_only_unstarted_current_claim_and_preserves_cancellation() {
    let db = fixture().await;
    let id = queue(&db.pool, ControlJobKind::BuildBatch, 1).await;
    let first = claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(900),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(release_unstarted(&db.pool, &first).await.unwrap());
    let second = claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(900),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        !release_unstarted(&db.pool, &first).await.unwrap(),
        "old drain must not release replacement"
    );
    assert_ne!(first.lease_token, second.lease_token);
    request_cancellation(&db.pool, id).await.unwrap();
    assert!(release_unstarted(&db.pool, &second).await.unwrap());
    assert_eq!(
        get(&db.pool, id).await.unwrap().unwrap().status,
        ControlJobStatus::Cancelled
    );
    assert!(claim_next(
        &db.pool,
        ControlJobKind::BuildBatch,
        Duration::from_secs(900)
    )
    .await
    .unwrap()
    .is_none());
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL; run database regressions serially"]
async fn only_published_reclaimed_outcomes_count_as_retries() {
    use crate::services::observability_state::{RETRY_FAILED, RETRY_SUCCEEDED};
    use std::sync::atomic::Ordering::Relaxed;
    let db = fixture().await;
    let kind = ControlJobKind::BuildBatch;
    let counts = || {
        (
            RETRY_SUCCEEDED[3].load(Relaxed),
            RETRY_FAILED[3].load(Relaxed),
        )
    };
    let (ok, failed) = counts();
    for outcome in ["ordinary", "cancelled", "requeued", "success", "failure"] {
        let id = queue(&db.pool, kind, 1).await;
        let claim = || async {
            claim_matching(&db.pool, Lane::Build, &[kind], Duration::from_secs(30))
                .await
                .unwrap()
                .unwrap()
        };
        let first = claim().await;
        assert!(!first.reclaimed);
        if outcome == "ordinary" {
            publish_outcome(&db.pool, &first, Ok(serde_json::json!({})))
                .await
                .unwrap();
            assert_eq!(counts(), (ok, failed));
            continue;
        }
        sqlx::query(r#"UPDATE "ControlPlaneJobs" SET lease_expires_at_utc=clock_timestamp()-interval '1 second' WHERE id=$1"#)
            .bind(id).execute(&db.pool).await.unwrap();
        let retry = claim().await;
        assert!(retry.reclaimed);
        match outcome {
            "cancelled" => {
                request_cancellation(&db.pool, id).await.unwrap();
            }
            "requeued" => {
                sqlx::query(
                    r#"UPDATE "ControlPlaneJobs" SET input_revision=input_revision+1 WHERE id=$1"#,
                )
                .bind(id)
                .execute(&db.pool)
                .await
                .unwrap();
            }
            _ => {}
        }
        let result = if outcome == "failure" {
            Err("fixture failure".to_owned())
        } else {
            Ok(serde_json::json!({}))
        };
        publish_outcome(&db.pool, &retry, result).await.unwrap();
        // Retrying a publication with its original lease cannot count twice.
        publish_outcome(&db.pool, &retry, Err("stale reply".to_owned()))
            .await
            .unwrap();
        match outcome {
            "requeued" => {
                assert_eq!(counts(), (ok, failed));
                let next = claim().await;
                assert!(!next.reclaimed);
                publish_outcome(&db.pool, &next, Ok(serde_json::json!({})))
                    .await
                    .unwrap();
            }
            "cancelled" => assert_eq!(counts(), (ok, failed)),
            "success" => assert_eq!(counts(), (ok + 1, failed)),
            "failure" => assert_eq!(counts(), (ok + 1, failed + 1)),
            _ => unreachable!(),
        }
    }
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL; run database regressions serially"]
async fn retry_counter_counts_committed_expired_claims_and_keeps_stale_writes_fenced() {
    use crate::services::observability_state::RECLAIMED;
    use std::sync::atomic::Ordering::Relaxed;
    let db = fixture().await;
    let before = RECLAIMED[7].load(Relaxed); // SecurityDerivation, a fixed label.
    let id = queue(&db.pool, ControlJobKind::SecurityDerivation, 1).await;
    let first = claim_next(
        &db.pool,
        ControlJobKind::SecurityDerivation,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(RECLAIMED[7].load(Relaxed), before);
    assert!(claim_next(
        &db.pool,
        ControlJobKind::SecurityDerivation,
        Duration::from_secs(30)
    )
    .await
    .unwrap()
    .is_none());
    sqlx::query(r#"UPDATE "ControlPlaneJobs" SET lease_expires_at_utc = clock_timestamp() - interval '1 second' WHERE id = $1"#)
        .bind(id).execute(&db.pool).await.unwrap();
    let second = claim_next(
        &db.pool,
        ControlJobKind::SecurityDerivation,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(RECLAIMED[7].load(Relaxed), before + 1);
    assert!(!complete(
        &db.pool,
        id,
        first.lease_token,
        first.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    assert!(release_unstarted(&db.pool, &second).await.unwrap());
    let third = claim_next(
        &db.pool,
        ControlJobKind::SecurityDerivation,
        Duration::from_secs(30),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        RECLAIMED[7].load(Relaxed),
        before + 1,
        "re-admitting unstarted work is not expired-lease recovery"
    );
    assert!(complete(
        &db.pool,
        id,
        third.lease_token,
        third.input_revision,
        serde_json::json!({})
    )
    .await
    .unwrap());
    db.close().await;
}
