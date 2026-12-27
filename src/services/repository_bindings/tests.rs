use super::*;

#[test]
fn scan_counts_distinguish_created_and_updated_challenges() {
    let mut counts = ChallengeSyncCounts::default();
    counts.record(crate::services::git_sync::ManifestImportResult {
        challenge_id: 10,
        created: true,
        build_queued: false,
        generator_build_queued: false,
        runtime_update_deferred: false,
        grading_update_deferred: false,
        attachment_synced: true,
    });
    counts.record(crate::services::git_sync::ManifestImportResult {
        challenge_id: 10,
        created: false,
        build_queued: false,
        generator_build_queued: false,
        runtime_update_deferred: false,
        grading_update_deferred: false,
        attachment_synced: true,
    });
    counts.record(crate::services::git_sync::ManifestImportResult {
        challenge_id: 11,
        created: true,
        build_queued: false,
        generator_build_queued: false,
        runtime_update_deferred: false,
        grading_update_deferred: false,
        attachment_synced: true,
    });
    assert_eq!(
        counts,
        ChallengeSyncCounts {
            imported: 2,
            updated: 1,
        }
    );
}

#[test]
fn safe_retained_updates_do_not_block_missing_challenge_reconciliation() {
    assert!(missing_challenge_reconciliation_is_safe(0));
    assert!(!missing_challenge_reconciliation_is_safe(1));
}

#[test]
fn scans_release_the_mutable_checkout_before_importing_snapshot_files() {
    let source = include_str!("../repository_bindings.rs");
    let snapshot = source
        .find(".immutable_snapshot(&dest, id)")
        .expect("scan creates an immutable checkout snapshot");
    let import = source
        .find("import_repository_snapshot_manifest(")
        .expect("scan imports snapshot manifests");
    assert!(snapshot < import);
    assert!(source.contains("snapshot.manifest_identity(m).await"));
    assert!(!source.contains("discover_events(&dest)"));
}

#[test]
fn scan_messages_are_bounded_before_history_and_wire_serialization() {
    let messages = (0..300)
        .map(|index| format!("{index}: {}", "x".repeat(4_000)))
        .collect();
    let bounded = bound_scan_messages(messages);
    assert_eq!(bounded.len(), MAX_SCAN_MESSAGES + 1);
    assert!(bounded[..MAX_SCAN_MESSAGES]
        .iter()
        .all(|message| message.chars().count() <= MAX_SCAN_MESSAGE_CHARS));
    assert!(bounded.last().unwrap().contains("omitted"));
}

#[test]
fn event_preflight_rejects_missing_and_nested_event_roots() {
    assert!(validate_event_preflight(
        &["one/.gzevent".into(), "two/.gzevent".into()],
        &["one/.gzevent".into()]
    )
    .is_ok());
    assert!(validate_event_preflight(
        &["parent/.gzevent".into(), "parent/child/.gzevent".into()],
        &[]
    )
    .is_err());
    let missing = validate_event_preflight(
        &["replacement/.gzevent".into()],
        &["existing/.gzevent".into()],
    )
    .unwrap_err()
    .to_string();
    assert!(missing.contains("explicitly migrate, detach, or archive"));
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn new_repository_events_default_to_unlisted_and_rescans_preserve_admin_visibility() {
    let f = crate::services::git_sync::repository_fixture().await;
    for (name, setting, expected, rates) in [
        ("omitted", "", true, 0_i64),
        (
            "unlisted",
            "hidden: true\nbloodBonus: 52459530",
            true,
            52459530,
        ),
        ("public", "hidden: false\nbloodBonus: 0", false, 0),
    ] {
        let path = format!("{name}/.gzevent");
        tokio::fs::create_dir_all(f.root.join(name)).await.unwrap();
        let file = f.root.join(&path);
        tokio::fs::write(&file, format!("title: {name}\n{setting}\n"))
            .await
            .unwrap();
        let manifest = crate::services::git_sync::parse_event_manifest(&file)
            .await
            .unwrap();
        let (id, created) = upsert_event_game(&f.state, f.binding.id, &manifest, &path, f.now)
            .await
            .unwrap();
        assert!(created);
        let settings = || {
            sqlx::query_as::<_, (bool, i64)>(
                r#"SELECT hidden, blood_bonus_value FROM "Games" WHERE id=$1"#,
            )
            .bind(id)
            .fetch_one(f.state.pg())
        };
        assert_eq!(settings().await.unwrap(), (expected, rates));
        sqlx::query(r#"UPDATE "Games" SET hidden=$2, blood_bonus_value=10 WHERE id=$1"#)
            .bind(id)
            .bind(!expected)
            .execute(f.state.pg())
            .await
            .unwrap();
        let rescanned = upsert_event_game(&f.state, f.binding.id, &manifest, &path, f.now)
            .await
            .unwrap();
        assert_eq!(rescanned, (id, false));
        assert_eq!(settings().await.unwrap(), (!expected, 10));
    }
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn repository_game_refresh_rejects_a_pending_hard_delete() {
    use std::str::FromStr;

    use sea_orm::SqlxPostgresConnector;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
        .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .unwrap();
    let schema = format!("repo_game_pending_{}", uuid::Uuid::new_v4().simple());
    sqlx::query(&format!(r#"CREATE SCHEMA "{schema}""#))
        .execute(&admin)
        .await
        .unwrap();
    let options = PgConnectOptions::from_str(&database_url)
        .unwrap()
        .options([("search_path", schema.as_str())]);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::query(
        r#"CREATE TABLE "Games" (
             id INTEGER PRIMARY KEY,
             event_manifest_path TEXT,
             deletion_pending BOOLEAN NOT NULL DEFAULT FALSE
           )"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let game_id = (uuid::Uuid::new_v4().as_u128() % 1_000_000_000) as i32 + 1;
    sqlx::query(
        r#"INSERT INTO "Games" (id, event_manifest_path, deletion_pending)
           VALUES ($1, 'old/.gzevent', TRUE)"#,
    )
    .bind(game_id)
    .execute(&pool)
    .await
    .unwrap();
    let database = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());

    let error = update_bound_game_manifest_path(&database, game_id, "new/.gzevent")
        .await
        .expect_err("repository refresh crossed a durable game deletion fence");
    assert_eq!(error.status(), axum::http::StatusCode::CONFLICT);
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            r#"SELECT event_manifest_path FROM "Games" WHERE id = $1"#,
        )
        .bind(game_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "old/.gzevent"
    );

    sqlx::query(r#"UPDATE "Games" SET deletion_pending = FALSE WHERE id = $1"#)
        .bind(game_id)
        .execute(&pool)
        .await
        .unwrap();
    update_bound_game_manifest_path(&database, game_id, "new/.gzevent")
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            r#"SELECT event_manifest_path FROM "Games" WHERE id = $1"#,
        )
        .bind(game_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "new/.gzevent"
    );

    drop(database);
    pool.close().await;
    sqlx::query(&format!(r#"DROP SCHEMA "{schema}" CASCADE"#))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
}
