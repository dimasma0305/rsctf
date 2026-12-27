use super::super::*;
use super::import_with_game_lock;
use crate::app_state::AppState;
use crate::models::data::{game, repo_binding};
use crate::models::internal::configs::AppConfig;
use crate::services::cache::InMemoryCache;
use crate::services::container::NoopContainerManager;
use crate::services::token::TokenService;
use crate::storage::LocalBlobStorage;
use crate::utils::enums::{ChallengeBuildStatus, RepoWatchStatus};
use sea_orm::SqlxPostgresConnector;
use sea_orm_migration::MigratorTrait;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;

#[tokio::test]
#[ignore = "requires a dedicated Docker 28 daemon, GitHub, and disposable PostgreSQL"]
async fn docker28_imports_pinned_example_and_runs_deterministic_generator() {
    use crate::services::challenge_images::inspect_matches_immutable_reference;
    use crate::services::container::DockerContainerManager;
    use crate::services::repository_bindings::RepoScanOutcome;
    use crate::utils::test_database::TestDatabase;

    const REPO: &str = "https://github.com/dimasma0305/rsctf-challenges.git";
    const COMMIT: &str = "c74d785f6887b7a59adc462b6276213c2cf3b063";
    assert_eq!(
        std::env::var("RSCTF_TEST_VARIANT_DOCKER28").as_deref(),
        Ok("1")
    );
    assert!(std::env::var("DOCKER_HOST").is_ok_and(|host| host.starts_with("unix://")));
    let docker = bollard::Docker::connect_with_local_defaults().unwrap();
    let version = docker.version().await.unwrap().version.unwrap();
    assert!(
        version.starts_with("28."),
        "expected Docker 28, got {version}"
    );

    // The environment supplies one persisted key for the isolated installation.
    let mut config = AppConfig::default();
    assert_eq!(config.event_vpn_credential_key.len(), 32);
    let test_db = TestDatabase::new("variant_docker").await;
    let database = SqlxPostgresConnector::from_sqlx_postgres_pool(test_db.pool.clone());
    crate::migrations::Migrator::up(&database, None)
        .await
        .unwrap();
    let root =
        std::env::temp_dir().join(format!("rsctf-variant-docker28-{}", uuid::Uuid::new_v4()));
    config.storage_root = root.to_string_lossy().into_owned();
    let state = AppState::new(
        database,
        Arc::new(config),
        Arc::new(InMemoryCache::new()),
        Arc::new(LocalBlobStorage::new(root.join("blobs"))),
        TokenService::new("disposable-variant-import-test-key", 60),
        Arc::new(DockerContainerManager::connect().unwrap()),
    );
    let binding_id: i32 = sqlx::query_scalar(
        r#"INSERT INTO "RepoBindings" (repo_url, git_ref, interval_seconds, status, created_at_utc, push_on_edit)
           VALUES ($1, $2, 60, $3, clock_timestamp(), FALSE) RETURNING id"#,
    )
    .bind(REPO)
    .bind(COMMIT)
    .bind(RepoWatchStatus::Active as i16)
    .fetch_one(state.pg())
    .await
    .unwrap();
    let scan = crate::services::repo_binding_scheduler::run_manual(state.clone(), binding_id)
        .await
        .unwrap();
    assert_eq!(scan.outcome, RepoScanOutcome::Success, "{scan:?}");
    assert_eq!(scan.failures, 0);
    assert_eq!(scan.games_created, 1);
    assert_eq!(scan.challenges_imported, 9);
    let commit: Option<String> =
        sqlx::query_scalar(r#"SELECT last_commit_sha FROM "RepoBindings" WHERE id = $1"#)
            .bind(binding_id)
            .fetch_one(state.pg())
            .await
            .unwrap();
    assert_eq!(commit.as_deref(), Some(COMMIT));
    let games: Vec<(i32, bool)> =
        sqlx::query_as(r#"SELECT id, hidden FROM "Games" WHERE repo_binding_id = $1"#)
            .bind(binding_id)
            .fetch_all(state.pg())
            .await
            .unwrap();
    let [(game_id, true)] = games.as_slice() else {
        panic!("expected exactly one hidden event");
    };
    let challenge_counts: (i64, i64) = sqlx::query_as(
        r#"SELECT COUNT(*), COUNT(*) FILTER (WHERE NOT is_enabled) FROM "GameChallenges" WHERE game_id = $1"#,
    )
    .bind(game_id)
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(challenge_counts, (9, 9));

    let services: Vec<(i16, Option<String>)> = sqlx::query_as(
        r#"SELECT build_status, build_image_digest FROM "GameChallenges"
            WHERE game_id = $1 AND build_context_subdir IS NOT NULL"#,
    )
    .bind(game_id)
    .fetch_all(state.pg())
    .await
    .unwrap();
    assert_eq!(services.len(), 6);
    for (status, digest) in services {
        assert_eq!(status, ChallengeBuildStatus::Success as i16);
        let digest = digest.unwrap();
        let image = docker.inspect_image(&digest).await.unwrap();
        assert!(inspect_matches_immutable_reference(&image, &digest));
    }
    // A successful generator digest requires two successful starts with matching output.
    let generators: Vec<(i16, Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT variant_generator_build_status, variant_generator_image, variant_generator_digest
             FROM "GameChallenges" WHERE game_id = $1 AND variant_generator_build_context_subdir IS NOT NULL"#,
    )
    .bind(game_id)
    .fetch_all(state.pg())
    .await
    .unwrap();
    let [(status, Some(image), Some(digest))] = generators.as_slice() else {
        panic!("expected exactly one generator with an immutable digest");
    };
    assert_eq!(*status, ChallengeBuildStatus::Success as i16);
    assert_eq!(image, digest);
    let inspected = docker.inspect_image(digest).await.unwrap();
    assert!(inspect_matches_immutable_reference(&inspected, digest));

    drop(state);
    test_db.close().await;
    tokio::fs::remove_dir_all(root).await.unwrap();
    println!("Docker {version}: 9 disabled challenges, 6 immutable service builds, 1 deterministic generator, 0 scan failures");
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn repository_generator_source_queues_once_and_freezes_at_event_start() {
    let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
        .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(crate::migrations::test_pg_connect_options(&database_url))
        .await
        .expect("connect test database");
    let schema = format!("variant_generator_{}", uuid::Uuid::new_v4().simple());
    sqlx::query(&format!(r#"CREATE SCHEMA "{schema}""#))
        .execute(&admin)
        .await
        .expect("create isolated schema");
    let options = crate::migrations::test_pg_connect_options(&database_url)
        .options([("search_path", schema.as_str())]);
    let pool = PgPoolOptions::new()
        .max_connections(6)
        .connect_with(options)
        .await
        .expect("connect isolated pool");
    let database = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
    crate::migrations::Migrator::up(&database, None)
        .await
        .expect("migrate isolated schema");

    let root = std::env::temp_dir().join(format!(
        "rsctf-generator-regression-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut config = AppConfig::default();
    config.storage_root = root.to_string_lossy().into_owned();
    config.jwt_secret = "0123456789abcdef0123456789abcdef".to_string();
    config.event_vpn_credential_key = "0123456789abcdef0123456789abcdef".to_string();
    let state = AppState::new(
        database,
        Arc::new(config),
        Arc::new(InMemoryCache::new()),
        Arc::new(LocalBlobStorage::new(root.join("blobs"))),
        TokenService::new("0123456789abcdef0123456789abcdef", 60),
        Arc::new(NoopContainerManager),
    );
    let binding = repo_binding::ActiveModel {
        repo_url: Set("https://github.com/example/challenges.git".to_string()),
        git_ref: Set(Some("main".to_string())),
        github_token: Set(None),
        interval_seconds: Set(60),
        status: Set(RepoWatchStatus::Active),
        last_commit_sha: Set(None),
        last_scan_message: Set(None),
        last_scan_utc: Set(None),
        next_scan_utc: Set(None),
        created_at_utc: Set(Utc::now()),
        push_on_edit: Set(false),
        ..Default::default()
    }
    .insert(&state.db)
    .await
    .expect("insert binding");
    let (public_key, private_key) = crate::utils::crypto_utils::generate_game_keypair();
    let now = Utc::now();
    let game = game::ActiveModel {
        id: Set(super::repository_fixture::fixture_game_id()),
        title: Set("Generator event".to_string()),
        public_key: Set(public_key),
        private_key: Set(private_key),
        summary: Set(String::new()),
        content: Set(String::new()),
        hidden: Set(false),
        practice_mode: Set(false),
        accept_without_review: Set(false),
        allow_user_submissions: Set(false),
        writeup_required: Set(false),
        invite_code: Set(None),
        team_member_count_limit: Set(0),
        container_count_limit: Set(0),
        start_time_utc: Set(now + chrono::Duration::hours(1)),
        end_time_utc: Set(now + chrono::Duration::hours(2)),
        writeup_deadline: Set(now + chrono::Duration::hours(2)),
        writeup_note: Set(String::new()),
        blood_bonus_value: Set(0),
        repo_binding_id: Set(Some(binding.id)),
        event_manifest_path: Set(Some("event/.gzevent".to_string())),
        challenge_configuration_revision: Set(1),
        configuration_revision: Set(0),
        ad_allow_snapshot_download: Set(false),
        ad_scoring_paused: Set(false),
        ad_control_revision: Set(1),
        ad_epoch_ticks: Set(8),
        koth_epoch_ticks: Set(12),
        koth_cycle_ticks: Set(3),
        koth_champion_cooldown_ticks: Set(1),
        koth_claim_confirmation_ticks: Set(2),
        ..Default::default()
    }
    .insert(&state.db)
    .await
    .expect("insert game");

    let challenge_dir = root
        .join("repos")
        .join(binding.id.to_string())
        .join("event/misc/generated");
    tokio::fs::create_dir_all(challenge_dir.join("generator"))
        .await
        .unwrap();
    tokio::fs::create_dir_all(challenge_dir.join("dist"))
        .await
        .unwrap();
    tokio::fs::write(challenge_dir.join("dist/README.txt"), "generated per team")
        .await
        .unwrap();
    tokio::fs::write(
        challenge_dir.join("generator/Dockerfile"),
        "FROM scratch\nCOPY generate /generate\nENTRYPOINT [\"/generate\"]\n",
    )
    .await
    .unwrap();
    let generator = challenge_dir.join("generator/generate");
    tokio::fs::write(&generator, "revision-one\n")
        .await
        .unwrap();
    let manifest = challenge_dir.join("challenge.yaml");
    tokio::fs::write(
        &manifest,
        "name: Generated\ntype: StaticAttachment\ncategory: Misc\nprovide: dist\nvariantMode: PerParticipation\nsolveReceiptMode: Disabled\n",
    )
    .await
    .unwrap();

    let first = import_with_game_lock(&state, game.id, &manifest)
        .await
        .expect("import auto-built generator");
    assert!(first.created);
    assert!(!first.build_queued);
    assert!(first.generator_build_queued);
    let challenge_id = first.challenge_id;
    let queued = game_challenge::Entity::find_by_id(challenge_id)
        .one(&state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        queued.variant_generator_build_context_subdir.as_deref(),
        Some(GENERATOR_CONTEXT_SUBDIR)
    );
    assert_eq!(
        queued.variant_generator_build_status,
        ChallengeBuildStatus::Queued
    );
    assert_eq!(queued.variant_generator_image, None);
    assert_eq!(queued.variant_generator_digest, None);
    assert!(queued.original_archive_blob_path.is_some());

    let digest = format!("sha256:{}", "a".repeat(64));
    sqlx::query(
        r#"UPDATE "GameChallenges"
              SET variant_generator_build_status = $2,
                  variant_generator_image = $3,
                  variant_generator_digest = $3,
                  variant_generator_last_build_log = 'contract passed'
            WHERE id = $1"#,
    )
    .bind(challenge_id)
    .bind(ChallengeBuildStatus::Success as i16)
    .bind(&digest)
    .execute(state.pg())
    .await
    .unwrap();
    let unchanged = import_with_game_lock(&state, game.id, &manifest)
        .await
        .expect("unchanged generator reuses immutable identity");
    assert!(!unchanged.generator_build_queued);
    let stable = game_challenge::Entity::find_by_id(challenge_id)
        .one(&state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stable.variant_generator_digest.as_deref(), Some(&*digest));

    tokio::fs::write(&generator, "revision-two\n")
        .await
        .unwrap();
    let changed = import_with_game_lock(&state, game.id, &manifest)
        .await
        .expect("changed generator queues a new build");
    assert!(changed.generator_build_queued);
    let changed_row = game_challenge::Entity::find_by_id(challenge_id)
        .one(&state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        changed_row.variant_generator_build_status,
        ChallengeBuildStatus::Queued
    );
    assert_eq!(changed_row.variant_generator_digest, None);

    sqlx::query(
        r#"UPDATE "GameChallenges"
              SET variant_generator_build_status = $2,
                  variant_generator_image = $3,
                  variant_generator_digest = $3
            WHERE id = $1"#,
    )
    .bind(challenge_id)
    .bind(ChallengeBuildStatus::Success as i16)
    .bind(&digest)
    .execute(state.pg())
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "Games" SET start_time_utc = clock_timestamp() - INTERVAL '1 second' WHERE id = $1"#)
        .bind(game.id)
        .execute(state.pg())
        .await
        .unwrap();
    tokio::fs::write(&generator, "revision-three\n")
        .await
        .unwrap();
    assert!(import_with_game_lock(&state, game.id, &manifest)
        .await
        .unwrap_err()
        .to_string()
        .contains("frozen at event start"));
    let frozen = game_challenge::Entity::find_by_id(challenge_id)
        .one(&state.db)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        frozen.variant_generator_build_status,
        ChallengeBuildStatus::Success
    );
    assert_eq!(frozen.variant_generator_digest.as_deref(), Some(&*digest));

    drop(state);
    pool.close().await;
    sqlx::query(&format!(r#"DROP SCHEMA "{schema}" CASCADE"#))
        .execute(&admin)
        .await
        .unwrap();
    let _ = tokio::fs::remove_dir_all(root).await;
}
