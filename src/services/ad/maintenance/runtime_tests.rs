//! Real Docker acceptance for maintenance followed by normal service recovery.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::patch_image_tests::{evidence, starter};
use crate::services::{
    ad::{
        reset_fixture::{docker, docker_state, LiveService},
        scoring::test_fixture::ad_scoring_fixture,
    },
    container::docker_installation_scope,
    control_jobs::{self, ControlJobKind},
};
use serde_json::{json, Value};
use std::{process::Command, time::Duration};
use uuid::Uuid;

struct Image(String);
impl Drop for Image {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["image", "rm", &self.0])
            .output();
    }
}

async fn healthy(service: &LiveService) {
    for _ in 0..25 {
        let output = Command::new("docker").args([
            "exec", &service.0, "python", "-c",
            "import urllib.request; print(urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=1).read().decode().strip())",
        ]).output().unwrap();
        if output.status.success() && output.stdout == b"ok\n" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("replacement HTTP health did not become ready");
}

#[tokio::test]
#[ignore = "requires PostgreSQL, local Docker and the CI static-flag-service image"]
async fn maintenance_replaces_real_docker_services_and_reset_uses_new_base() {
    let old = std::env::var("RSCTF_TEST_CONTAINER_IMAGE").unwrap();
    let source = LiveService(docker(&["create", &old]));
    let new = Image(docker(&[
        "commit",
        "--change",
        "LABEL fixture.maintenance=new",
        &source.0,
    ]));
    let patched = Image(docker(&[
        "commit",
        "--change",
        "LABEL fixture.maintenance=patch",
        &source.0,
    ]));
    assert_ne!(old, new.0);
    assert_ne!(old, patched.0);
    let scope = docker_installation_scope();
    let launch = |image: &str| {
        LiveService(docker(&[
            "run",
            "-d",
            "--label",
            &format!("rsctf.managed={scope}"),
            "--label",
            &format!("rsctf.scope={scope}"),
            image,
        ]))
    };
    let first = launch(&old);
    let second = launch(&patched.0);
    let unrelated = launch(&old);
    let unrelated_before = docker(&[
        "inspect",
        "--format",
        "{{.Image}} {{.State.StartedAt}}",
        &unrelated.0,
    ]);
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let runtime_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(12)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let state = docker_state(&runtime_pool);
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    let capture = crate::services::traffic::start_capture_reconciler(state.clone(), rx);
    let mut setup = pool.begin().await.unwrap();
    sqlx::raw_sql(
        r#"SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "Games" SET hidden=true,end_time_utc=now()+interval '1 hour' WHERE id=900001;
        UPDATE "GameChallenges" SET ad_self_hosted=false,ad_allow_self_reset=true,
          expose_port=8080 WHERE id=900031;"#,
    )
    .execute(&mut *setup)
    .await
    .unwrap();
    sqlx::query(
        r#"UPDATE "GameChallenges" SET build_status=1,build_image_digest=$1,container_image=$1 WHERE id=900031"#,
    )
    .bind(&old)
    .execute(&mut *setup)
    .await
    .unwrap();
    setup.commit().await.unwrap();
    for (id, backend, image) in [(900041, &first.0, &old), (900042, &second.0, &patched.0)] {
        sqlx::query(
            r#"UPDATE "AdTeamServices" SET container_id=$2,published_image_backend=$2,
            published_image_ref=$3 WHERE id=$1"#,
        )
        .bind(id)
        .bind(backend)
        .bind(image)
        .execute(pool)
        .await
        .unwrap();
    }
    let archive = starter();
    let tree = crate::services::ad::patches::PatchManifest::from_zip(&archive)
        .unwrap()
        .tree_id();
    sqlx::query(
        r#"INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive,zip_patch_enabled)
        VALUES(900031,$1,$2,true)"#,
    )
    .bind(&tree)
    .bind(archive)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_image_ref=$1 WHERE challenge_id=900031"#)
        .bind(&old)
        .execute(pool)
        .await
        .unwrap();
    let before = evidence(pool).await;
    let window = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "CompetitionMaintenanceWindows"(id,game_id,actor_id,state)
        VALUES($1,900001,$2,'Requested')"#,
    )
    .bind(window)
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .unwrap();
    assert!(super::enter_if_due(&state, fixture.game_id).await.unwrap());
    sqlx::query(
        r#"UPDATE "GameChallenges" SET container_image=$1,build_image_digest=$1 WHERE id=900031"#,
    )
    .bind(&new.0)
    .execute(pool)
    .await
    .unwrap();
    control_jobs::enqueue(
        pool,
        ControlJobKind::CompetitionResume,
        "maintenance-native",
        fixture.game_id,
        None,
        Uuid::new_v4(),
        &"2".repeat(64),
        json!({"windowId":window}),
    )
    .await
    .unwrap();
    let resume = control_jobs::claim_next(
        pool,
        ControlJobKind::CompetitionResume,
        Duration::from_secs(60),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        super::execute_resume(&state, &resume).await.unwrap()["resumed"],
        true
    );
    for retired in [&first.0, &second.0] {
        assert!(!Command::new("docker")
            .args(["inspect", retired])
            .output()
            .unwrap()
            .status
            .success());
    }
    assert_eq!(evidence(pool).await, before);
    let pin: (String, i64) = sqlx::query_as(r#"SELECT runtime_image_ref,runtime_generation FROM "AdPatchStarters" WHERE challenge_id=900031"#)
        .fetch_one(pool).await.unwrap();
    assert_eq!(pin, (new.0.clone(), 1));
    // Resume retires the endpoints; the ordinary provisioner publishes replacements.
    let game = crate::services::game_config::load_game(&state, fixture.game_id)
        .await
        .unwrap();
    assert_eq!(
        crate::services::ad::provision::ensure_ad_containers(
            &state, &game, None, false, false, false, None
        )
        .await
        .unwrap(),
        (2, 0)
    );
    let mut replacements = Vec::new();
    for id in [900041, 900042] {
        let row: Value =
            sqlx::query_scalar(r#"SELECT to_jsonb(s) FROM "AdTeamServices" s WHERE id=$1"#)
                .bind(id)
                .fetch_one(pool)
                .await
                .unwrap();
        let live = LiveService(row["container_id"].as_str().unwrap().to_owned());
        assert_eq!(
            docker(&["inspect", "--format", "{{.Image}}", &live.0]),
            new.0
        );
        assert_eq!(
            docker(&["inspect", "--format", "{{.State.Running}}", &live.0]),
            "true"
        );
        assert_eq!(row["published_image_ref"], new.0);
        assert!(row["previous_image_ref"].is_null());
        healthy(&live).await;
        replacements.push(live);
    }
    let other_before: Value =
        sqlx::query_scalar(r#"SELECT to_jsonb(s) FROM "AdTeamServices" s WHERE id=900042"#)
            .fetch_one(pool)
            .await
            .unwrap();
    // Give the normal reset path an active fixture round; no cooldown override.
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=false WHERE id=900108"#)
        .execute(pool)
        .await
        .unwrap();
    control_jobs::enqueue(pool, ControlJobKind::AdReset, "ad-service:900041", fixture.game_id,
        Some(900031), Uuid::new_v4(), &"3".repeat(64),
        json!({"serviceId":900041,"participationId":900021,"playerPolicy":true,"expectedBackendId":replacements[0].0}))
        .await.unwrap();
    let reset = control_jobs::claim_next(pool, ControlJobKind::AdReset, Duration::from_secs(60))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reset.input["patchRuntimeGeneration"], 1);
    assert_eq!(
        crate::services::ad::reset::execute_job(&state, &reset)
            .await
            .unwrap()["reset"],
        true
    );
    let reset_id: String =
        sqlx::query_scalar(r#"SELECT container_id FROM "AdTeamServices" WHERE id=900041"#)
            .fetch_one(pool)
            .await
            .unwrap();
    let reset_live = LiveService(reset_id);
    assert_ne!(reset_live.0, replacements[0].0);
    assert_eq!(
        docker(&["inspect", "--format", "{{.Image}}", &reset_live.0]),
        new.0
    );
    healthy(&reset_live).await;
    let flag: String = sqlx::query_scalar(
        r#"SELECT flag FROM "AdFlags" WHERE round_id=900108 AND team_service_id=900041"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(docker(&["exec", &reset_live.0, "cat", "/flag"]) == flag);
    let other_after: Value =
        sqlx::query_scalar(r#"SELECT to_jsonb(s) FROM "AdTeamServices" s WHERE id=900042"#)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(other_after, other_before);
    // Replaying the completed maintenance job cannot destroy either replacement.
    super::execute_resume(&state, &resume).await.unwrap();
    assert_eq!(
        docker(&["inspect", "--format", "{{.State.Running}}", &reset_live.0]),
        "true"
    );
    assert_eq!(
        docker(&[
            "inspect",
            "--format",
            "{{.State.Running}}",
            &replacements[1].0
        ]),
        "true"
    );
    assert_eq!(
        docker(&[
            "inspect",
            "--format",
            "{{.Image}} {{.State.StartedAt}}",
            &unrelated.0
        ]),
        unrelated_before
    );
    shutdown.send_replace(true);
    capture.await.unwrap();
    runtime_pool.close().await;
    fixture.cleanup().await;
}
