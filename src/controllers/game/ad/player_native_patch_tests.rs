//! One real local-build attempt, from a player's ZIP to the restored service.
use super::*;
use crate::services::{ad::patches::builds, ad_engine};
use serde_json::json;

async fn response_json(response: axum::response::Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 8192)
            .await
            .unwrap(),
    )
    .unwrap()
}

async fn check_service(pool: &sqlx::PgPool, expected: &str, config: &str) -> LiveService {
    let (id, image, host, port): (String, String, String, i32) = sqlx::query_as(
        r#"SELECT container_id,published_image_ref,host,port FROM "AdTeamServices"
           WHERE id=900041 AND published_image_backend=container_id"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let live = LiveService(id);
    assert_eq!(image, expected);
    assert_eq!(
        docker(&["inspect", "--format", "{{.Image}}", &live.0]),
        config
    );
    // Use the same built-in TCP checker as an A&D round, then independently
    // verify the current fixture round was delivered to the new container.
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let (status, _) = ad_engine::validate_koth_functional_readiness(
                None,
                &host,
                port,
                8,
                900031,
                Duration::from_secs(2),
            )
            .await;
            if status == ad_engine::AdCheckStatus::Ok {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    let planted: String = sqlx::query_scalar(
        r#"SELECT flag FROM "AdFlags" WHERE team_service_id=900041 AND round_id=900108"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(docker(&["exec", &live.0, "cat", "/flag"]) == planted);
    live
}

#[tokio::test]
#[ignore = "requires PostgreSQL, a registry-pinned smoke starter and the confined Docker builder"]
async fn native_repository_starter_build_activate_check_and_rollback() {
    let digest = std::env::var("RSCTF_NATIVE_PATCH_TEST_DIGEST").unwrap();
    assert!(crate::services::challenge_images::is_repository_digest(
        &digest
    ));
    let original = docker(&["image", "inspect", "--format", "{{.Id}}", &digest]);
    let fixture = ad_scoring_fixture().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(12)
        .connect_with((*fixture.pool.connect_options()).clone())
        .await
        .unwrap();
    let state = docker_state(&pool);
    let captain = cycle::register_service_with_recipe(
        &pool,
        &digest,
        &digest,
        8080,
        Some("FROM rsctf-starter\nCOPY src/revision /app/revision\n"),
    )
    .await;
    let scope = docker_installation_scope();
    let donor = LiveService(docker(&[
        "run",
        "--pull=never",
        "-d",
        "--network=none",
        "--label",
        &format!("rsctf.managed={scope}"),
        "--label",
        &format!("rsctf.scope={scope}"),
        &original,
    ]));
    sqlx::query(
        r#"UPDATE "AdTeamServices" SET container_id=$1,published_image_backend=$1,
           published_image_ref=$2 WHERE id=900041"#,
    )
    .bind(&donor.0)
    .bind(&digest)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES (900041) ON CONFLICT DO NOTHING"#)
        .execute(&pool)
        .await
        .unwrap();
    let token = state
        .token
        .issue(captain, Role::User, "fixture-one", "kind-test")
        .unwrap();
    let app = super::super::router().with_state(state.clone());
    let prefix = "/api/game/900001/ad/challenges/900031";
    let zip = cycle::source_zip(b"native-patch\n");
    let upload = |resource: &str| {
        app.clone().oneshot(
            Request::post(format!("{prefix}/{resource}"))
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/zip")
                .header("x-rsctf-expected-revision", "0")
                .header("x-rsctf-expected-service", "900041")
                .body(Body::from(zip.clone()))
                .unwrap(),
        )
    };
    let preview = response_json(upload("patch-preview").await.unwrap()).await;
    assert_eq!(preview["patchAllowed"], true);
    assert_eq!(
        preview["changes"],
        json!([{"path":"src/revision","kind":"Modified"}])
    );
    let saved = response_json(upload("patch-revisions").await.unwrap()).await;
    let commit = saved["commitId"].as_str().unwrap();
    let path = format!("{prefix}/patch-revisions/1");
    let status = || {
        app.clone().oneshot(
            Request::get(format!("{path}/build?service=900041&commit={commit}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let queued = response_json(status().await.unwrap()).await;
    assert_eq!(queued["status"], "Queued");
    let attempt = queued["attempt"].as_str().unwrap();
    let _candidate_tag = TestImage(format!("rsctf-patch/{scope}:{attempt}"));
    builds::tests::run_native_pass(&state).await;
    let ready = response_json(status().await.unwrap()).await;
    assert_eq!(ready["status"], "Ready", "build receipt: {ready}");
    assert_eq!(ready["attempt"], attempt);
    assert_eq!(ready["canActivate"], true);
    let (candidate, daemon): (String, String) = sqlx::query_as(
        r#"SELECT c.local_image_ref,c.local_daemon_id FROM "AdPatchCandidates" c
           JOIN "AdTeamServices" s ON s.id=c.service_id JOIN "AdPatchStarters" st USING(challenge_id)
           WHERE c.service_id=900041 AND c.revision=1 AND c.local_image_ref=c.config_digest
             AND st.runtime_image_ref=$1 AND s.published_image_ref=$1 AND s.container_id=$2"#,
    ).bind(&digest).bind(&donor.0).fetch_one(&pool).await.unwrap();
    assert_ne!(candidate, original);
    assert_eq!(daemon, docker(&["info", "--format", "{{.ID}}"]));
    assert!(
        builds::verify_local_image(&state, "wrong-daemon", None, Some(&donor.0), &candidate)
            .await
            .is_err()
    );

    let (stop, rx) = tokio::sync::watch::channel(false);
    let capture = crate::services::traffic::start_capture_reconciler(state.clone(), rx);
    let mut services = Vec::new();
    for (kind, endpoint, payload, reference, config) in [
        (
            ControlJobKind::AdActivate,
            format!("{path}/activate"),
            Some(json!({"service":900041,"attempt":attempt})),
            &candidate,
            &candidate,
        ),
        (
            ControlJobKind::AdRollback,
            "/api/Game/900001/Ad/Services/900041/Rollback".into(),
            None,
            &digest,
            &original,
        ),
    ] {
        if payload.is_none() {
            // Advance only this fixture past the normal reset cooldown.
            sqlx::query(r#"UPDATE "AdTeamServices" SET last_reset_at=now()-interval '1 day' WHERE id=900041"#)
                .execute(&pool).await.unwrap();
        }
        let response = player_post(&app, &token, endpoint, Uuid::new_v4(), payload)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let job = control_jobs::claim_next(&pool, kind, Duration::from_secs(120))
            .await
            .unwrap()
            .unwrap();
        let result = crate::services::ad::reset::execute_job(&state, &job)
            .await
            .unwrap();
        assert_eq!(result["reset"], true);
        assert!(control_jobs::complete(
            &pool,
            job.model.id,
            job.lease_token,
            job.input_revision,
            result
        )
        .await
        .unwrap());
        let live = check_service(&pool, reference, config).await;
        if reference == &candidate {
            assert_eq!(
                docker(&["exec", &live.0, "cat", "/app/revision"]),
                "native-patch"
            );
        } else {
            docker(&["exec", &live.0, "test", "!", "-e", "/app/revision"]);
        }
        services.push(live);
    }
    stop.send_replace(true);
    capture.await.unwrap();
    pool.close().await;
    fixture.cleanup().await;
}
