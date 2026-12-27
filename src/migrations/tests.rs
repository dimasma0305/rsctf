use std::{collections::HashSet, str::FromStr};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions as _, Connection as _};

use super::{ensure_no_other_database_clients, migration_ledger_diff, Migrator, MigratorTrait};

#[test]
fn recent_migration_identities_preserve_shipped_order() {
    let names = Migrator::migrations()
        .into_iter()
        .map(|migration| migration.name().to_owned())
        .collect::<Vec<_>>();

    assert_eq!(names.len(), 250);
    assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len());
    let recent = [
        "m0108_koth_observer_rotation_operations",
        "m0109_operator_console_latest_rows",
        "m0110_participation_review_indexes",
        "m0111_game_event_feed_cursor",
        "m0112_koth_target_reporters",
        "m0113_koth_reporter_routing_revision",
        "m0114_submission_feed_cursor",
        "m0115_flag_egress_feed_cursor",
        "m0116_game_event_feed_pending",
        "m0242_participation_provision_jobs",
        "m0243_koth_api_revocation_fence",
        "m0244_koth_api_player_rotation_cooldown",
        "m0250_team_signature_key_index",
        "m0251_koth_referee_retry",
        "m0252_player_credential_operations",
        "m0260_ad_control_revisions",
        "m0261_control_plane_jobs",
        "m0262_challenge_import_jobs",
        "m0263_control_job_cancellation",
        "m0264_blob_staging_operations",
        "m0265_game_notice_delivery",
        "m0266_competition_maintenance",
        "m0270_worker_workload_quarantine",
        "m0271_worker_enrollment_operations",
        "m0272_event_sensor_batches",
        "m0273_receipt_variant_lifecycle",
        "m0280_traffic_capture_inventory",
        "m0281_anticheat_read_bounds",
        "m0282_docker_image_cleanup_jobs",
        "m0283_incremental_anticheat_reconciliation",
        "m0284_anticheat_dirty_outboxes",
        "m0285_honeypot_telemetry_buckets",
        "m0286_docker_image_cleanup_order",
        "m0290_distributed_proxy_admission",
        "m0300_game_clone_operations",
        "m0301_admin_credential_jobs",
        "m0302_credential_mutation_recovery",
        "m0303_mail_outbox",
        "m0304_platform_settings_operations",
        "m0305_event_vpn_override_operations",
        "m0306_bulk_challenge_mutations",
        "m0307_division_revision_operations",
        "m0308_team_invite_rotation",
        "m0309_flag_import_operations",
        "m0310_player_container_operations",
        "m0311_blob_deletion_operations",
        "m0312_traffic_archive_admission",
        "m0313_game_configuration_operations",
        "m0314_team_profile_operations",
        "m0315_exercise_api_bounds",
        "m0316_exercise_container_operations",
        "m0317_blob_stage_publication_owner",
        "m0318_player_container_operation_recovery",
        "m0319_exercise_container_operation_recovery",
        "m0320_revisioned_mutations",
        "m0321_account_link_attempts",
        "m0322_managed_api_tokens",
        "m0323_repo_binding_scheduler",
        "m0330_mail_preparation_slots",
        "m0331_username_scoreboard_invalidation",
        "m0332_repository_manifest_lookup",
        "m0333_account_mail_consumption",
        "m0334_flag_import_staging",
        "m0340_player_read_indexes",
        "m0341_account_link_delivery_activation",
        "m0342_game_purge_operations",
        "m0343_event_history_purge_trigger_authorization",
        "m0344_admin_user_import_history",
        "m0345_flag_import_lease_repair",
        "m0346_clone_destination_deletion",
        "m0347_writeup_grades",
        "m0348_local_container_capacity",
        "m0349_image_preflight_results",
        "m0350_event_history_purge_outbox_delete",
        "m0351_ai_chat_links",
        "m0352_ai_chat_disclosure",
        "m0353_solver_uploads",
        "m0354_agent_artifacts",
        "m0355_sealed_late_evidence",
        "m0356_telemetry_global_usage_repair",
        "m0357_variant_flag_uniqueness",
        "m0358_hint_publication",
        "m0359_game_schedule_changes",
        "m0360_backend_cleanup_claims",
        "m0361_worker_certificate_rotation",
        "m0362_pending_backend_cleanup",
        "m0363_challenge_runtime_profiles",
        "m0364_bootstrap_setup",
        "m0365_operational_readiness",
        "m0366_ad_patch_starters",
        "m0367_ad_patch_revisions",
        "m0368_byoc_source_history",
        "m0369_anonymous_image_cleanup",
        "m0370_ad_patch_build_queue",
        "m0371_ad_patch_starter_images",
        "m0372_ad_service_image_history",
        "m0373_ad_patch_candidate_image_digests",
        "m0374_ad_previous_image_rollback",
        "m0375_ad_patch_registry_receipt",
        "m0376_ad_patch_activation",
        "m0377_ad_patch_activity",
        "m0378_ad_ssh_sources",
        "m0379_ad_ssh_recovery",
        "m0380_ad_shared_patch_changes",
        "m0381_ad_team_storage",
        "m0382_ad_team_endpoints",
        "m0383_ad_worker_round_scope",
        "m0384_ad_worker_relays",
        "m0385_ad_zip_access",
        "m0386_ad_patch_unlocks",
        "m0387_starter_download_after_unlock",
        "m0388_ad_patch_edit_policy",
        "m0389_native_patch_builds",
        "m0390_large_patch_images",
        "m0391_ad_patch_executable_permissions",
        "m0392_ad_patch_runtime_generations",
        "m0393_error_inbox",
        "m0394_challenge_image_repairs",
        "m0395_stateless_ad",
        "m0396_patch_image_identity",
        "m0397_honeypot_attribution",
        "m0398_ad_patch_team_delay",
        "m0399_ad_zip_activity_defaults",
        "m0400_ad_published_zips",
        "m0401_ad_automatic_zip_sharing",
        "m0402_overall_weights",
        "m0403_ad_deployed_revisions",
        "m0404_static_flag_progress",
        "m0405_ad_zip_sharing",
        "m0406_ad_ssh_own_flag",
        "m0407_ad_service_cooldowns",
        "m0408_ad_service_timeline",
        "m0409_ad_sla_decisions",
        "m0410_shared_open_receipts",
        "m0411_team_removal_leases",
        "m0412_session_authorization",
        "m0413_capture_objects",
        "m0414_submission_credit",
        "m0415_challenge_scoring",
        "m0416_team_capacity",
        "m0417_repository_rollouts",
        "m0418_repository_flag_rollouts",
        "m0419_event_blood_bonus_defaults",
    ];
    assert_eq!(&names[names.len() - recent.len()..], recent);
}

#[test]
fn migration_ledger_requires_an_exact_version_set() {
    let expected = vec!["m0001".to_owned(), "m0002".to_owned()];
    let current = expected.clone();
    assert_eq!(
        migration_ledger_diff(&expected, &current),
        (Vec::new(), Vec::new())
    );

    let applied = vec!["m0001".to_owned(), "m9999".to_owned()];
    assert_eq!(
        migration_ledger_diff(&expected, &applied),
        (vec!["m0002".to_owned()], vec!["m9999".to_owned()])
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL administrator via RSCTF_TEST_DATABASE_URL"]
async fn exclusive_cutover_allows_own_pool_but_rejects_an_old_client() {
    let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
        .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let role_name = format!("rsctf_cutover_{suffix}");
    let database_name = role_name.clone();
    let password = uuid::Uuid::new_v4().simple().to_string();
    assert!(role_name
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'));

    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .unwrap();
    sqlx::query(&format!(
        r#"CREATE ROLE "{role_name}" LOGIN PASSWORD '{password}' NOSUPERUSER"#
    ))
    .execute(&admin)
    .await
    .unwrap();
    sqlx::query(&format!(
        r#"CREATE DATABASE "{database_name}" OWNER "{role_name}""#
    ))
    .execute(&admin)
    .await
    .unwrap();

    let process_application_name = format!("rsctf:migrate:test:{suffix}");
    let process_options = PgConnectOptions::from_str(&database_url)
        .unwrap()
        .database(&database_name)
        .username(&role_name)
        .password(&password)
        .application_name(&process_application_name)
        .disable_statement_logging();
    let process_pool = PgPoolOptions::new()
        .min_connections(2)
        .max_connections(2)
        .connect_with(process_options)
        .await
        .unwrap();
    let is_superuser: bool =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = current_user")
            .fetch_one(&process_pool)
            .await
            .unwrap();
    assert!(!is_superuser);
    ensure_no_other_database_clients(&process_pool)
        .await
        .expect("both own baseline connections share one process identity");

    let own_sessions: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM pg_stat_activity
            WHERE datname = current_database() AND application_name = $1"#,
    )
    .bind(&process_application_name)
    .fetch_one(&process_pool)
    .await
    .unwrap();
    assert_eq!(own_sessions, 2);

    let old_options = PgConnectOptions::from_str(&database_url)
        .unwrap()
        .database(&database_name)
        .username(&role_name)
        .password(&password)
        .application_name("legacy-rsctf-web")
        .disable_statement_logging();
    let old_connection = sqlx::PgConnection::connect_with(&old_options)
        .await
        .unwrap();
    let blocked = ensure_no_other_database_clients(&process_pool)
        .await
        .expect_err("a different application name in the same database must block");
    assert!(blocked
        .to_string()
        .contains("found 1 other PostgreSQL client"));
    old_connection.close().await.unwrap();
    ensure_no_other_database_clients(&process_pool)
        .await
        .expect("disconnecting the old client clears the cutover fence");

    process_pool.close().await;
    // The admission assertions above are the cutover contract. PostgreSQL
    // can still be retiring a closed pool's backend under coverage load;
    // fixture disposal must not impose an unrelated two-second deadline.
    // This UUID-named database belongs exclusively to this test.
    sqlx::query(&format!(r#"DROP DATABASE "{database_name}" WITH (FORCE)"#))
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query(&format!(r#"DROP ROLE "{role_name}""#))
        .execute(&admin)
        .await
        .unwrap();
}
