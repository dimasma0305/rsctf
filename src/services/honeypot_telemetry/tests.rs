use std::str::FromStr as _;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use super::*;

impl HoneypotTelemetry {
    pub(crate) fn assert_next_browser_hit(
        &self,
        kind: &str,
        actor: Option<Uuid>,
        session: Option<Uuid>,
    ) {
        let event = self
            .receiver
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .try_recv()
            .unwrap();
        assert_eq!(event.user_id, actor);
        assert_eq!(event.evidence.kind, kind);
        assert_eq!(event.evidence.session_owner, session);
        assert_eq!(event.ip_hint.as_deref(), Some("192.0.2.x"));
    }
}

fn observation(at: DateTime<Utc>, hits: i64) -> HoneypotObservation {
    HoneypotObservation {
        evidence: Evidence::protocol(),
        ip_hint: Some("192.0.2.x".into()),
        user_id: None,
        bait: "/.env".to_string(),
        source_hash: vec![7; 32],
        user_agent: Some("agent".to_string()),
        observed_at: at,
        estimated_hits: hits,
        sampled_hits: hits.saturating_sub(1),
    }
}

#[test]
fn admission_samples_excess_and_keeps_the_queue_bounded() {
    let telemetry = HoneypotTelemetry::with_capacity(1);
    let now = Instant::now();
    let source = vec![3; 32];
    let mut admitted = Vec::new();
    for _ in 0..(SOURCE_BURST + SAMPLE_EVERY) {
        if let Some(token) = telemetry.admit_hashed_at(source.clone(), "/.env", 100, now) {
            admitted.push(token);
        }
    }
    assert_eq!(admitted.len(), SOURCE_BURST as usize + 1);
    assert_eq!(
        admitted.last().unwrap().estimated_hits,
        i64::from(SAMPLE_EVERY)
    );
    assert!(telemetry.enqueue_tcp("ssh:22", admitted.remove(0)));
    assert!(!telemetry.enqueue_tcp("ssh:22", admitted.remove(0)));
    let counters = telemetry.counters();
    assert_eq!(counters.accepted, u64::from(SOURCE_BURST + 1));
    assert_eq!(counters.sampled, u64::from(SAMPLE_EVERY));
    assert_eq!(counters.queue_dropped, 1);
    assert_eq!(telemetry.sender.max_capacity(), 1);
}

#[test]
fn discarded_hot_source_requests_do_not_spend_global_admission() {
    let telemetry = HoneypotTelemetry::with_capacity(1);
    let now = Instant::now();
    for _ in 0..1_000 {
        let _ = telemetry.admit_hashed_at(vec![1; 32], "/.env", 100, now);
    }
    assert!(telemetry
        .admit_hashed_at(vec![2; 32], "/.env", 100, now)
        .is_some());
}

#[test]
fn aggregation_coalesces_one_source_bait_and_minute() {
    let mut pending = HashMap::new();
    let first = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 1).unwrap();
    merge_observation(&mut pending, observation(first, 1));
    merge_observation(
        &mut pending,
        observation(first + chrono::Duration::seconds(30), 32),
    );
    assert_eq!(pending.len(), 1);
    let aggregate = pending.values().next().unwrap();
    assert_eq!(aggregate.hit_count, 33);
    assert_eq!(aggregate.sampled_count, 31);
    assert_eq!(aggregate.first_seen, first);
    assert_eq!(aggregate.last_seen, first + chrono::Duration::seconds(30));
}

#[test]
fn shared_sources_keep_separate_accounts() {
    let mut pending = HashMap::new();
    let first = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 1).unwrap();
    merge_observation(&mut pending, observation(first, 1));
    let mut authenticated = observation(first + chrono::Duration::seconds(1), 1);
    authenticated.user_id = Some(Uuid::new_v4());
    merge_observation(&mut pending, authenticated);

    assert_eq!(pending.len(), 2);
    assert_eq!(
        pending.keys().filter(|key| key.user_id.is_some()).count(),
        1
    );
}

#[test]
fn stored_fields_are_utf8_safe_and_strictly_capped() {
    let value = "é".repeat(200);
    let capped = cap_text(&value, 255);
    assert!(capped.len() <= 255);
    assert!(capped.is_char_boundary(capped.len()));
    assert_eq!(cap_text("short", 10), "short");
}

#[test]
fn row_budget_trim_covers_a_maximum_aggregate_batch() {
    assert!(
        RETENTION_DELETE_BATCH
            >= i64::try_from(MAX_AGGREGATES_PER_BATCH).expect("batch size fits i64")
    );
}

#[tokio::test]
async fn failed_database_batch_is_dropped_with_an_explicit_hit_count() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://unused:unused@127.0.0.1:9/unused")
        .unwrap();
    pool.close().await;
    let mut pending = HashMap::new();
    merge_observation(&mut pending, observation(Utc::now(), 32));
    let counters = CounterSet::default();
    flush_pending(&pool, &mut pending, &counters).await;
    let counters = counters.snapshot();
    assert_eq!(counters.database_failures, 1);
    assert_eq!(counters.database_dropped_hits, 32);
    assert!(pending.is_empty());
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn postgres_batches_upsert_counts_and_expire_only_global_aggregates() {
    let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
        .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .expect("connect test database");
    let schema = format!("honeypot_aggregate_{}", Uuid::new_v4().simple());
    sqlx::query(&format!(r#"CREATE SCHEMA "{schema}""#))
        .execute(&admin)
        .await
        .expect("create test schema");
    let options = PgConnectOptions::from_str(&database_url)
        .expect("parse database URL")
        .options([("search_path", schema.as_str())]);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .expect("connect isolated pool");
    sqlx::raw_sql(
        r#"
        CREATE TABLE "HoneypotHits" (
            id INTEGER GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
            game_id INTEGER NULL,
            participation_id INTEGER NULL,
            user_id UUID NULL,
            bait TEXT NOT NULL,
            remote_ip TEXT NOT NULL DEFAULT '',
            user_agent TEXT NULL,
            hit_at_utc TIMESTAMPTZ NOT NULL,
            bucket_start_utc TIMESTAMPTZ NULL,
            source_hash BYTEA NULL,
            hit_count BIGINT NOT NULL DEFAULT 1,
            sampled_count BIGINT NOT NULL DEFAULT 0,
            last_hit_at_utc TIMESTAMPTZ NULL
        );
        CREATE UNIQUE INDEX ux_honeypot_hits_aggregate_bucket
            ON "HoneypotHits" (bucket_start_utc, bait, source_hash)
            WHERE bucket_start_utc IS NOT NULL AND source_hash IS NOT NULL;
        CREATE INDEX ix_honeypot_hits_global_retention
            ON "HoneypotHits" ((COALESCE(bucket_start_utc, hit_at_utc)), id)
            WHERE game_id IS NULL AND participation_id IS NULL;
        "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(crate::migrations::m0397_honeypot_attribution::UP_SQL)
            .execute(&pool)
            .await
            .unwrap();
    }
    // Keep every observation in one aggregate minute regardless of when
    // the test starts. A wall-clock value in the minute's final seconds
    // otherwise makes the concurrent offsets spill into a second row.
    let old = Utc::now() - chrono::Duration::days(RETENTION_AGE_DAYS + 1);
    let bucket_millis = old.timestamp_millis().div_euclid(BUCKET_MILLIS) * BUCKET_MILLIS;
    let at = Utc
        .timestamp_millis_opt(bucket_millis + 5_000)
        .single()
        .expect("aggregate test bucket is a valid timestamp");
    let mut pending = HashMap::new();
    merge_observation(&mut pending, observation(at, 1));
    merge_observation(
        &mut pending,
        observation(at + chrono::Duration::seconds(1), 32),
    );
    persist_batch(&pool, pending.into_values().collect())
        .await
        .unwrap();
    let mut second = HashMap::new();
    merge_observation(
        &mut second,
        observation(at + chrono::Duration::seconds(2), 1),
    );
    persist_batch(&pool, second.into_values().collect())
        .await
        .unwrap();
    let mut replicas = Vec::new();
    for offset in 0..8 {
        let pool = pool.clone();
        replicas.push(tokio::spawn(async move {
            let mut batch = HashMap::new();
            merge_observation(
                &mut batch,
                observation(at + chrono::Duration::seconds(3 + offset), 1),
            );
            persist_batch(&pool, batch.into_values().collect())
                .await
                .unwrap();
        }));
    }
    for replica in replicas {
        replica.await.unwrap();
    }
    let row: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT COUNT(*)::BIGINT, MAX(hit_count), MAX(sampled_count)
             FROM "HoneypotHits""#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row, (1, 42, 31));
    let owner = Uuid::new_v4();
    let mut contexts = HashMap::new();
    for (kind, user_id, session_owner) in [
        ("verified", Some(owner), None),
        ("verified", Some(Uuid::new_v4()), None),
        ("sessionOnly", None, Some(owner)),
        ("anonymous", None, None),
    ] {
        let mut item = observation(at, 1);
        item.evidence = Evidence {
            kind,
            session_owner,
        };
        item.user_id = user_id;
        merge_observation(&mut contexts, item);
    }
    persist_batch(&pool, contexts.into_values().collect())
        .await
        .unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT count(DISTINCT user_id), count(session_owner), count(*)
           FROM "HoneypotHits" WHERE remote_ip = '' AND ip_hint = '192.0.2.x'"#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (2, 1, 5));

    sqlx::query(
        r#"INSERT INTO "HoneypotHits"
               (game_id, participation_id, bait, remote_ip, hit_at_utc)
           VALUES (NULL, NULL, 'legacy-global', '', $1)"#,
    )
    .bind(at)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "HoneypotHits"
               (game_id, participation_id, bait, remote_ip, hit_at_utc)
           VALUES (1, 2, 'retained-event-evidence', '', $1)"#,
    )
    .bind(at)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(enforce_age_retention(&pool).await.unwrap(), 6);
    let remaining: Vec<(Option<i32>, String)> =
        sqlx::query_as(r#"SELECT game_id, bait FROM "HoneypotHits" ORDER BY id"#)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        remaining,
        vec![(Some(1), "retained-event-evidence".to_string())]
    );

    sqlx::query(
        r#"INSERT INTO "HoneypotHits"
               (game_id, participation_id, bait, remote_ip, hit_at_utc)
           SELECT NULL, NULL, 'budget-' || value, '', clock_timestamp()
             FROM generate_series(1, 9) AS value"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let (first_replica, second_replica) = tokio::join!(
        enforce_row_budget_with(&pool, 5, 3),
        enforce_row_budget_with(&pool, 5, 3),
    );
    let concurrently_deleted = first_replica.unwrap() + second_replica.unwrap();
    assert!((3..=4).contains(&concurrently_deleted));
    let _ = enforce_row_budget_with(&pool, 5, 3).await.unwrap();
    let global_rows: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::BIGINT FROM "HoneypotHits"
            WHERE game_id IS NULL AND participation_id IS NULL"#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(global_rows, 5);

    // Independent replica writers cannot each grow the table between
    // periodic sweeps: insert and trim share one transaction-level lock.
    let mut replica_writes = Vec::new();
    for offset in 0..8_u8 {
        let pool = pool.clone();
        replica_writes.push(tokio::spawn(async move {
            let mut item = observation(Utc::now(), 1);
            item.bait = format!("replica-{offset}");
            item.source_hash = vec![offset.saturating_add(20); 32];
            let mut batch = HashMap::new();
            merge_observation(&mut batch, item);
            persist_batch_with_budget(
                &pool,
                batch.into_values().collect(),
                5,
                MAX_AGGREGATES_PER_BATCH as i64,
            )
            .await
            .unwrap();
        }));
    }
    for write in replica_writes {
        write.await.unwrap();
    }
    let rows_after_replicas: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::BIGINT FROM "HoneypotHits"
            WHERE game_id IS NULL AND participation_id IS NULL"#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows_after_replicas, 5);

    pool.close().await;
    sqlx::query(&format!(r#"DROP SCHEMA "{schema}" CASCADE"#))
        .execute(&admin)
        .await
        .unwrap();
}
