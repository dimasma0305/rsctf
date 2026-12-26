#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

#[test]
fn traces_only_keep_fixed_reasons_timing_and_opaque_sites() {
    use crate::utils::error::{site_id, AppError};
    use std::time::Duration;
    use trace::{Trace, Verb};

    let error = AppError::internal("password=private /host/private.rs flag{hidden}");
    let mut detail = Trace::failure(&error);
    let custom_method = axum::http::Method::from_bytes(b"PRIVATE").unwrap();
    detail.http(
        Verb::from(&custom_method),
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        Duration::MAX,
        None,
    );
    let json = serde_json::to_value(detail).unwrap();
    assert_eq!(json["cause"], "Internal");
    assert_eq!(json["method"], "OTHER");
    assert_eq!(json["elapsedMs"], u32::MAX);
    let site = json["site"].as_str().unwrap();
    assert_eq!(site.split('-').next().unwrap().len(), 16);
    assert_eq!(
        site_id("src/utils/error.rs", 12, 3),
        site_id(r"C:\build\src\utils\error.rs", 12, 3)
    );
    let trace = Trace::job("AdReset", Duration::from_millis(75), Some(&error));
    let job = serde_json::to_value(trace).unwrap();
    assert_eq!(job["jobKind"], "AdReset");
    assert_eq!(job["elapsedMs"], 75);
    assert_eq!(job["site"], site);
    let timeout = serde_json::to_value(Trace::job("private", Duration::ZERO, None)).unwrap();
    assert!(timeout.get("jobKind").is_none());
    assert_eq!(timeout["cause"], "JobTimeout");
    for secret in [
        "PRIVATE", "private", "flag{", "password", "tests.rs", "src/",
    ] {
        assert!(!format!("{json}{job}{timeout}").contains(secret));
    }
    for (error, reason) in [
        (sqlx::Error::PoolTimedOut, "PoolTimeout"),
        (sqlx::Error::PoolClosed, "DatabaseConnection"),
        (sqlx::Error::RowNotFound, "MissingRow"),
    ] {
        let trace = Trace::failure(&AppError::SqlDatabase(error));
        assert_eq!(serde_json::to_value(trace).unwrap()["cause"], reason);
    }
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn configuration_failure_is_limited_per_challenge_across_replicas() {
    let db = crate::utils::test_database::TestDatabase::new("config_inbox").await;
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let code = "DockerEgressUnsupported";
    for _ in 0..2 {
        let replica = Queue::default();
        let mut events = replica.test_receiver().unwrap();
        for _ in 0..78 {
            replica.configuration_failure(code, 9, 10);
        }
        replica.configuration_failure(code, 9, 11);
        let pair = [events.try_recv().unwrap(), events.try_recv().unwrap()];
        assert_eq!(pair[0].context.game_id, Some(9));
        assert_eq!(pair[0].context.challenge_id, Some(10));
        assert_eq!(pair[1].context.challenge_id, Some(11));
        assert!(events.try_recv().is_err());
        store::write_batch(&db.pool, &pair).await.unwrap();
    }
    let counts: Vec<i64> = sqlx::query_scalar(r#"SELECT occurrences FROM "ErrorIssues""#)
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(counts, [1, 1]);
    sqlx::query(r#"UPDATE "ErrorIssues" SET last_seen=last_seen-$1"#)
        .bind(CONFIG_COOLDOWN_MS)
        .execute(&db.pool)
        .await
        .unwrap();
    let next = Queue::default();
    next.configuration_failure(code, 9, 10);
    store::write_batch(
        &db.pool,
        &[next.test_receiver().unwrap().try_recv().unwrap()],
    )
    .await
    .unwrap();
    let total: i64 = sqlx::query_scalar(r#"SELECT count(*) FROM "ErrorOccurrences""#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(total, 3);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn runtime_failure_groups_safe_typed_context_once() {
    use axum::response::IntoResponse;
    let db = crate::utils::test_database::TestDatabase::new("runtime_inbox").await;
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let operation = Uuid::new_v4();
    let response = crate::utils::error::AppError::container_runtime_unavailable(
        crate::utils::error::ContainerRuntimePhase::NetworkAttach,
    )
    .with_container_operation(58, 953, operation)
    .into_response();
    assert_eq!(
        response.status(),
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    let mut event = Event::new(
        "Api",
        response
            .extensions()
            .get::<capture::FailureCode>()
            .unwrap()
            .0,
    );
    event.route = "/api/game/{id}/container/{challengeId}".into();
    event.context = response
        .extensions()
        .get::<capture::FailureContext>()
        .unwrap()
        .0
        .clone();
    store::write_batch(&db.pool, &[event.clone(), event])
        .await
        .unwrap();
    let issues = store::list(
        &db.pool,
        store::ListQuery {
            status: None,
            reference: None,
            before: None,
            before_id: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].code, "ContainerRuntimeUnavailable");
    assert_eq!(issues[0].occurrences, 1);
    let context: serde_json::Value =
        sqlx::query_scalar(r#"SELECT context FROM "ErrorOccurrences""#)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(context["gameId"], 58);
    assert_eq!(context["challengeId"], 953);
    assert_eq!(context["operationId"], operation.to_string());
    assert_eq!(context["lifecyclePhase"], "NetworkAttach");
    for forbidden in ["message", "error", "path", "env", "flag", "credentials"] {
        assert!(context.get(forbidden).is_none());
    }
    db.close().await;
}

#[test]
fn automatic_browser_payload_is_closed_and_typed() {
    use super::BrowserReport as Report;
    let valid = r#"{"code":"ReactFailure","route":"Game","browser":"Firefox","os":"Linux"}"#;
    assert!(serde_json::from_str::<Report>(valid).is_ok());
    for extra in ["message", "stack", "url", "token", "body", "ip"] {
        let value = valid.replace("}", &format!(",\"{extra}\":\"private\"}}"));
        assert!(serde_json::from_str::<Report>(&value).is_err());
    }
    assert!(
        serde_json::from_str::<Report>(&valid.replace("Game", "/games/secret?flag=private"))
            .is_err()
    );
}

#[test]
fn admission_is_fixed_size_and_session_limited() {
    let queue = Queue::default();
    for _ in 0..20 {
        let mut event = Event::new("Browser", "ScriptFailure");
        event.session_hash = Some("session".into());
        assert!(queue.send(event));
    }
    let mut event = Event::new("Browser", "ScriptFailure");
    event.session_hash = Some("session".into());
    assert!(!queue.send(event));
    assert_eq!(queue.sender.max_capacity(), CAPACITY);
    let queue = Queue::default();
    for _ in 0..CAPACITY {
        assert!(queue.send(Event::new("Job", "BackgroundFailure")));
    }
    assert!(!queue.send(Event::new("Job", "BackgroundFailure")));
}

#[test]
fn session_ids_are_validated_and_keyed() {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert("x-rsctf-error-session", "secret-token".parse().unwrap());
    assert!(session_hash(&headers, "secret").is_none());
    headers.insert(
        "x-rsctf-error-session",
        Uuid::new_v4().to_string().parse().unwrap(),
    );
    assert_ne!(session_hash(&headers, "one"), session_hash(&headers, "two"));
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn grouping_recurrence_feedback_ownership_and_retention() {
    let db = crate::utils::test_database::TestDatabase::new("error_inbox").await;
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    // Migration is idempotent.
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let mut event = Event::new("Api", "InternalFailure");
    event.session_hash = Some("one".into());
    store::write_batch(&db.pool, &[event.clone(), event.clone()])
        .await
        .unwrap();
    let query = || store::ListQuery {
        status: None,
        reference: None,
        before: None,
        before_id: None,
    };
    let issues = store::list(&db.pool, query()).await.unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].occurrences, 1);
    let issue = issues[0].id;
    let by_reference = |reference| store::ListQuery {
        reference: Some(reference),
        ..query()
    };
    let found = store::list(&db.pool, by_reference(event.id)).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, issue);
    assert!(store::list(&db.pool, by_reference(Uuid::new_v4()))
        .await
        .unwrap()
        .is_empty());
    let mut replay = event.clone();
    replay.code = "AlternateClassification";
    store::write_batch(&db.pool, &[replay]).await.unwrap();
    assert_eq!(store::list(&db.pool, query()).await.unwrap().len(), 1);
    store::set_status(&db.pool, issue, "Resolved")
        .await
        .unwrap();
    let input = || store::FeedbackInput {
        reference: event.id,
        trying: "opened page".into(),
        expected: "page loads".into(),
        contact: false,
    };
    assert!(
        store::feedback(&db.pool, "wrong", Some(Uuid::new_v4()), input())
            .await
            .is_err()
    );
    store::feedback(&db.pool, "one", Some(Uuid::new_v4()), input())
        .await
        .unwrap();
    let details = store::detail(&db.pool, issue, None).await.unwrap();
    assert_eq!(details.feedback.len(), 1);
    assert!(details.feedback[0].contact_user.is_none());
    let mut next = event.clone();
    next.id = Uuid::new_v4();
    store::write_batch(&db.pool, &[next]).await.unwrap();
    let issues = store::list(&db.pool, query()).await.unwrap();
    assert_eq!(issues[0].status, "Recurring");
    assert_eq!(issues[0].occurrences, 2);
    assert_eq!(issues[0].affected_sessions, 1);
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let pool = db.pool.clone();
        tasks.push(tokio::spawn(async move {
            store::write_batch(&pool, &[Event::new("Job", "BackgroundFailure")]).await
        }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(
        store::list(&db.pool, query())
            .await
            .unwrap()
            .iter()
            .find(|x| x.source == "Job")
            .unwrap()
            .occurrences,
        8
    );
    let now = chrono::Utc::now().timestamp_millis();
    let hour = now / 3_600_000 * 3_600_000;
    for age in 0..=24_i64 {
        sqlx::query(
            r#"INSERT INTO "ErrorOccurrences"(id,issue_id,seen,release,git_sha,context)
            VALUES($1,$2,$3,'test','test','{}'::jsonb)"#,
        )
        .bind(Uuid::new_v4())
        .bind(issue)
        .bind(if age == 24 {
            hour - 23 * 3_600_000 - 1
        } else {
            now - age * 3_600_000
        })
        .execute(&db.pool)
        .await
        .unwrap();
    }
    let trend = store::detail(&db.pool, issue, None).await.unwrap().trend;
    assert_eq!(trend.len(), 24);
    assert_eq!(
        trend.last().unwrap().hour,
        hour,
        "current hour remains visible"
    );
    assert_eq!(trend.first().unwrap().hour, hour - 23 * 3_600_000);
    sqlx::query(r#"UPDATE "ErrorOccurrences" SET seen=0"#)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "ErrorFeedback" SET seen=0"#)
        .execute(&db.pool)
        .await
        .unwrap();
    store::write_batch(&db.pool, &[]).await.unwrap();
    assert!(store::detail(&db.pool, issue, None)
        .await
        .unwrap()
        .occurrences
        .is_empty());
    assert!(store::detail(&db.pool, issue, None)
        .await
        .unwrap()
        .feedback
        .is_empty());
    let mut held = db.pool.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(0x455252494e424f58_i64)
        .execute(&mut *held)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    assert!(
        store::write_batch(&db.pool, &[Event::new("Job", "StorageBlocked")])
            .await
            .is_err()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    // A brief stall exceeding one lock attempt must recover within the
    // batch deadline, without duplicating the recovered occurrence.
    let recovered = Event::new("Job", "StorageRecovered");
    let reference = recovered.id;
    let pool = db.pool.clone();
    let write = tokio::spawn(async move { store::write_batch(&pool, &[recovered]).await });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname=current_database() AND pg_backend_pid()=ANY(pg_blocking_pids(pid)))",
            )
            .fetch_one(&mut *held)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(130)).await;
    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(0x455252494e424f58_i64)
        .execute(&mut *held)
        .await
        .unwrap();
    drop(held);
    write.await.unwrap().unwrap();
    let recovered = store::list(&db.pool, by_reference(reference))
        .await
        .unwrap();
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].occurrences, 1);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn total_storage_caps_and_equal_timestamp_pagination() {
    let db = crate::utils::test_database::TestDatabase::new("error_bounds").await;
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    sqlx::query(r#"INSERT INTO "ErrorIssues"(id,fingerprint,source,code,route,location,first_seen,last_seen,first_release,last_release)
        SELECT md5(n::text)::uuid,md5(n::text),'Job','Test','','',$1,$1,'test','test' FROM generate_series(1,2100) n"#)
        .bind(now).execute(&db.pool).await.unwrap();
    let issue: Uuid =
        sqlx::query_scalar(r#"SELECT id FROM "ErrorIssues" ORDER BY id DESC LIMIT 1"#)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    sqlx::query(r#"INSERT INTO "ErrorOccurrences"(id,issue_id,seen,release,git_sha,context)
        SELECT md5(n::text)::uuid,$1,$2,'test','unknown','{}'::jsonb FROM generate_series(1,20100) n"#)
        .bind(issue).bind(now).execute(&db.pool).await.unwrap();
    // Replay a retained occurrence under a new classification at capacity.
    // Its temporary empty group must not displace another issue or sample.
    let mut replay = Event::new("Job", "Reclassified");
    replay.id = sqlx::query_scalar(r#"SELECT id FROM "ErrorOccurrences" ORDER BY id DESC LIMIT 1"#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    store::write_batch(&db.pool, &[replay]).await.unwrap();
    let count: i64 = sqlx::query_scalar(r#"SELECT count(*) FROM "ErrorIssues""#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(count, store::MAX_ISSUES);
    let count: i64 = sqlx::query_scalar(r#"SELECT count(*) FROM "ErrorOccurrences""#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(count, store::MAX_OCCURRENCES);
    let oldest: Uuid = sqlx::query_scalar(
        r#"SELECT id FROM "ErrorOccurrences" WHERE issue_id=$1 ORDER BY seen,id LIMIT 1"#,
    )
    .bind(issue)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let recent = store::detail(&db.pool, issue, None).await.unwrap();
    assert_eq!(recent.occurrences.len(), 50);
    assert!(recent.occurrences.iter().all(|item| item.id != oldest));
    let exact = store::detail(&db.pool, issue, Some(oldest)).await.unwrap();
    assert_eq!(exact.occurrences.len(), 1);
    assert_eq!(exact.occurrences[0].id, oldest);
    assert!(exact.occurrences[0].trace.is_none());
    let other: Uuid = sqlx::query_scalar(r#"SELECT id FROM "ErrorIssues" WHERE id <> $1 LIMIT 1"#)
        .bind(issue)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(matches!(
        store::detail(&db.pool, other, Some(oldest)).await,
        Err(crate::utils::error::AppError::NotFound(_))
    ));
    let first = store::list(
        &db.pool,
        store::ListQuery {
            status: None,
            reference: None,
            before: None,
            before_id: None,
        },
    )
    .await
    .unwrap();
    let last = first.last().unwrap();
    let second = store::list(
        &db.pool,
        store::ListQuery {
            status: None,
            reference: None,
            before: Some(last.last_seen),
            before_id: Some(last.id),
        },
    )
    .await
    .unwrap();
    assert_eq!(first.len(), 50);
    assert_eq!(second.len(), 50);
    assert!(second
        .iter()
        .all(|row| !first.iter().any(|old| old.id == row.id)));
    db.close().await;
}
