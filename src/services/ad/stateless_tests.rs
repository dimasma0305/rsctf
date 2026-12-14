use super::reset_fixture::{docker, docker_state, LiveService};
use super::scoring::test_fixture::ad_scoring_fixture;
use std::process::Command;

struct TestImage(String);
impl Drop for TestImage {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["image", "rm", &self.0])
            .output();
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL, Docker and the CI static-flag-service image"]
async fn docker_stateless_two_team_repair_and_image_gate() {
    let base = std::env::var("RSCTF_TEST_CONTAINER_IMAGE").unwrap();
    let template = LiveService(docker(&["create", &base]));
    let image = TestImage(docker(&["commit", "--change", "VOLUME /data", &template.0]));
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let runtime_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(12)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let state = docker_state(&runtime_pool);
    let scope = crate::services::container::docker_installation_scope();
    let mounted = LiveService(docker(&[
        "run",
        "-d",
        "--network",
        "none",
        "--label",
        &format!("rsctf.managed={scope}"),
        "--label",
        &format!("rsctf.scope={scope}"),
        "--env",
        "RSCTF_TEAM_ID=900011",
        &image.0,
    ]));
    let mount = || {
        docker(&[
            "inspect",
            "--format",
            "{{(index .Mounts 0).Name}}",
            &mounted.0,
        ])
    };
    let existing = mount();
    assert!(!existing.is_empty());
    let daemon = docker(&["info", "--format", "{{.ID}}"]);
    let rejected = super::patches::builds::verify_local_image(
        &state,
        &daemon,
        None,
        Some(&mounted.0),
        &image.0,
    )
    .await
    .unwrap_err();
    assert!(rejected
        .to_string()
        .contains(crate::services::container::stateless::VOLUMES));
    for failure in [
        state.containers.check_ad_runtime(&mounted.0).await,
        state.containers.destroy(&mounted.0).await,
    ] {
        assert!(failure
            .unwrap_err()
            .to_string()
            .contains(crate::services::container::stateless::MOUNT));
    }
    assert_eq!(mount(), existing);
    drop(mounted);
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(
        r#"SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
        UPDATE "AdRounds" SET finalized=FALSE WHERE id=900108;"#,
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        r#"UPDATE "GameChallenges" SET ad_self_hosted=FALSE,container_image='fixture',
        build_status=1,build_image_digest=$1,expose_port=8080 WHERE id=900031"#,
    )
    .bind(docker(&["image", "inspect", "--format", "{{.Id}}", &base]))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let game = crate::services::game_config::load_game(&state, fixture.game_id)
        .await
        .unwrap();
    let reconcile =
        || super::provision::ensure_ad_containers(&state, &game, None, false, false, false, None);
    let id = |service: i32| {
        sqlx::query_scalar::<_, String>(r#"SELECT container_id FROM "AdTeamServices" WHERE id=$1"#)
            .bind(service)
            .fetch_one(pool)
    };
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    let capture = crate::services::traffic::start_capture_reconciler(state.clone(), rx);
    assert_eq!(reconcile().await.unwrap(), (2, 0));
    let first = LiveService(id(900041).await.unwrap());
    let peer = LiveService(id(900042).await.unwrap());
    for id in [&first.0, &peer.0] {
        state.containers.check_ad_runtime(id).await.unwrap();
        assert_eq!(docker(&["inspect", "--format", "{{len .Mounts}}", id]), "0");
    }
    // A second replica must refuse a legacy image without retiring either team.
    let invalid = crate::services::container::ContainerSpec::ad_service(
        image.0.clone(),
        crate::services::container::ContainerResourceLimits {
            memory_limit: 128,
            cpu_count: 1,
            storage_limit: 64,
        },
        8080,
        900011,
        false,
        String::new(),
    );
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL rsctf.maintenance_writer='on'")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET build_image_digest=$1 WHERE id=900031"#)
        .bind(&image.0)
        .execute(&mut *tx)
        .await
        .unwrap();
    let approved = super::patches::starter::registration_image(&mut tx, 900031)
        .await
        .unwrap()
        .unwrap();
    let registration = state
        .containers
        .check_ad_approved_image(&approved)
        .await
        .unwrap_err();
    assert!(registration
        .to_string()
        .contains(crate::services::container::stateless::VOLUMES));
    tx.rollback().await.unwrap();
    for runtime in [state.clone(), docker_state(&runtime_pool)] {
        let error = runtime
            .containers
            .check_ad_patch_image(&first.0, &invalid)
            .await
            .unwrap_err();
        assert!(error
            .to_string()
            .contains(crate::services::container::stateless::VOLUMES));
        assert!(runtime.containers.create(invalid.clone()).await.is_err());
    }
    docker(&["stop", "-t", "1", &first.0]);
    assert_eq!(reconcile().await.unwrap(), (1, 0));
    let repaired = LiveService(id(900041).await.unwrap());
    assert_ne!(repaired.0, first.0);
    state
        .containers
        .check_ad_runtime(&repaired.0)
        .await
        .unwrap();
    assert_eq!(id(900042).await.unwrap(), peer.0);
    assert_eq!(reconcile().await.unwrap(), (0, 0));
    shutdown.send_replace(true);
    capture.await.unwrap();
    runtime_pool.close().await;
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn stateless_cutover_preserves_claims_and_fences_old_replicas() {
    use crate::migrations::{m0381_ad_team_storage, m0395_stateless_ad};
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    sqlx::raw_sql(m0381_ad_team_storage::UP_SQL)
        .execute(pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive,data_mount)
        VALUES(900031,repeat('a',64),'archive','/data');
        INSERT INTO "AdTeamStorageClaims"(participation_id,challenge_id,allocation_id)
        VALUES(900021,900031,gen_random_uuid());"#,
    )
    .execute(pool)
    .await
    .unwrap();
    let migrate = || sqlx::raw_sql(m0395_stateless_ad::UP_SQL).execute(pool);
    assert!(migrate().await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdTeamStorageClaims""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        1
    );
    sqlx::raw_sql(r#"DELETE FROM "AdTeamStorageClaims"; UPDATE "AdPatchStarters" SET data_mount_claimed=true"#).execute(pool).await.unwrap();
    assert!(migrate().await.is_err());
    sqlx::raw_sql(
        r#"SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "AdPatchStarters" SET data_mount_claimed=false;
        UPDATE "GameChallenges" SET ad_self_hosted=false WHERE id=900031;"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert!(migrate().await.is_err());
    sqlx::query(r#"UPDATE "AdTeamServices" SET host='',port=0,container_id=NULL"#)
        .execute(pool)
        .await
        .unwrap();
    migrate().await.unwrap();
    assert!(sqlx::query(r#"SELECT data_mount FROM "AdPatchStarters""#)
        .execute(pool)
        .await
        .is_err());
    let mut old = pool.acquire().await.unwrap();
    let mut current = pool.acquire().await.unwrap();
    sqlx::query("SET rsctf.stateless_ad='off'")
        .execute(&mut *old)
        .await
        .unwrap();
    let publish = r#"UPDATE "AdTeamServices" SET container_id='stateless' WHERE id=900041"#;
    let (legacy, upgraded) = tokio::join!(
        sqlx::query(publish).execute(&mut *old),
        sqlx::query(publish).execute(&mut *current)
    );
    assert!(legacy
        .unwrap_err()
        .to_string()
        .contains("coordinated stateless"));
    assert_eq!(upgraded.unwrap().rows_affected(), 1);
    drop((old, current));
    // Replaying the migration must not reject a new stateless service.
    migrate().await.unwrap();
    fixture.cleanup().await;
}
