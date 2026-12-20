//! One real local-build attempt, from a player's ZIP to the restored service.
use super::*;
use crate::services::{ad::patches::builds, ad_engine};
use serde_json::json;

#[path = "player_finals_tests.rs"]
mod finals;

#[derive(Debug, Clone, Copy)]
enum RollbackStage {
    Prepared,
    WaitingForCapture,
}

/// The capture timeout starts only after the Stop request commits. The job
/// can still be running with its new revision until the supervisor requeues it.
async fn wait_for_rollback(pool: &sqlx::PgPool, job: Uuid, stage: RollbackStage) {
    let mut last = None;
    let result = tokio::time::timeout(Duration::from_secs(45), async {
        loop {
            let row = sqlx::query_as::<_, (i16, i32, bool, bool)>(
                r#"SELECT j.status, j.input_revision,
                          COALESCE(j.input @> '{"resetPrepared":true}'
                            AND s.host='' AND s.port=0
                            AND s.container_id=j.input->>'retiredBackendId', FALSE),
                          EXISTS (SELECT 1 FROM "TrafficCaptureReconcileRequests" r
                            WHERE r.generation=(j.input->>'captureStopGeneration')::bigint
                              AND r.container_id=s.container_id AND r.action='Stop'
                              AND r.succeeded IS NULL)
                     FROM "ControlPlaneJobs" j
                     JOIN "AdTeamServices" s ON s.id=(j.input->>'serviceId')::integer
                    WHERE j.id=$1 AND j.kind='AdRollback' AND s.id=900041"#,
            )
            .bind(job)
            .fetch_one(pool)
            .await
            .unwrap();
            last = Some(row);
            let (status, revision, retired, pending) = row;
            assert!(
                matches!(status, 0 | 1),
                "rollback ended before {stage:?}: {row:?}"
            );
            match stage {
                RollbackStage::Prepared if status == 1 && retired => {
                    assert_eq!((revision, pending), (1, false));
                    return;
                }
                RollbackStage::WaitingForCapture if status == 0 => {
                    assert_eq!((revision, retired, pending), (2, true, true));
                    return;
                }
                _ => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
    .await;
    assert!(result.is_ok(), "rollback {job} timed out before {stage:?}, last (status, revision, retired, pending) = {last:?}");
}

async fn response_json(response: axum::response::Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 8192)
            .await
            .unwrap(),
    )
    .unwrap()
}

async fn check_service(pool: &sqlx::PgPool, service: i32, expected: &str, config: &str) -> String {
    let (id, image, host, port, challenge): (String, String, String, i32, i32) = sqlx::query_as(
        r#"SELECT container_id,published_image_ref,host,port,challenge_id FROM "AdTeamServices"
           WHERE id=$1 AND published_image_backend=container_id"#,
    )
    .bind(service)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        docker(&["inspect", "--format", "{{len .Mounts}}", &id]),
        "0"
    );
    assert_eq!(image, expected);
    assert_eq!(docker(&["inspect", "--format", "{{.Image}}", &id]), config);
    // Use the same built-in TCP checker as an A&D round, then independently
    // verify the current fixture round was delivered to the new container.
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let (status, _) = ad_engine::validate_koth_functional_readiness(
                None,
                &host,
                port,
                8,
                challenge,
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
        r#"SELECT f.flag FROM "AdFlags" f JOIN "AdRounds" r ON r.id=f.round_id
            WHERE f.team_service_id=$1 ORDER BY r.number DESC LIMIT 1"#,
    )
    .bind(service)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_file_only_flag(&id, &planted);
    id
}

async fn build_candidate(
    state: &crate::app_state::SharedState,
    app: &axum::Router,
    token: &str,
    challenge: i32,
    service: i32,
    revision: &[u8],
) -> (String, Uuid, TestImage) {
    let prefix = format!("/api/game/900001/ad/challenges/{challenge}");
    let zip = cycle::source_zip(revision);
    let upload = |resource: &str| {
        app.clone().oneshot(
            Request::post(format!("{prefix}/{resource}"))
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/zip")
                .header("x-rsctf-expected-revision", "0")
                .header("x-rsctf-expected-service", service.to_string())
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
            Request::get(format!("{path}/build?service={service}&commit={commit}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let queued = response_json(status().await.unwrap()).await;
    assert_eq!(queued["status"], "Queued");
    let attempt = queued["attempt"].as_str().unwrap();
    let scope = docker_installation_scope();
    let candidate_tag = TestImage(format!("rsctf-patch/{scope}:{attempt}"));
    builds::tests::run_native_pass(state).await;
    let ready = response_json(status().await.unwrap()).await;
    assert_eq!(ready["status"], "Ready", "build receipt: {ready}");
    assert_eq!(ready["attempt"], attempt);
    assert_eq!(ready["canActivate"], true);
    (path, attempt.parse().unwrap(), candidate_tag)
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
    let (stop, rx) = tokio::sync::watch::channel(false);
    let mut capture = crate::services::traffic::start_capture_reconciler(state.clone(), rx);
    let game = crate::services::game_config::load_game(&state, fixture.game_id)
        .await
        .unwrap();
    let provision = || {
        crate::services::ad::provision::ensure_ad_containers(
            &state, &game, None, false, false, false, None,
        )
    };
    assert_eq!(provision().await.unwrap(), (2, 0));
    let donor = LiveService(check_service(&pool, 900041, &digest, &original).await);
    let peer = LiveService(check_service(&pool, 900042, &digest, &original).await);
    assert_ne!(donor.0, peer.0);
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES (900041) ON CONFLICT DO NOTHING"#)
        .execute(&pool)
        .await
        .unwrap();
    let token = state
        .token
        .issue(captain, Role::User, "fixture-one", "kind-test")
        .unwrap();
    let app = super::super::router().with_state(state.clone());
    let (path, attempt, _candidate_tag) =
        build_candidate(&state, &app, &token, 900031, 900041, b"native-patch\n").await;
    let (candidate, daemon): (String, String) = sqlx::query_as(
        r#"SELECT c.local_image_ref,c.local_daemon_id FROM "AdPatchCandidates" c
           JOIN "AdTeamServices" s ON s.id=c.service_id JOIN "AdPatchStarters" st USING(challenge_id)
           WHERE c.service_id=900041 AND c.revision=1 AND c.local_image_ref IN (c.config_digest,c.manifest_digest)
             AND st.runtime_image_ref=$1 AND s.published_image_ref=$1 AND s.container_id=$2"#,
    ).bind(&digest).bind(&donor.0).fetch_one(&pool).await.unwrap();
    assert_ne!(candidate, original);
    assert_eq!(daemon, docker(&["info", "--format", "{{.ID}}"]));
    assert!(
        builds::verify_local_image(&state, "wrong-daemon", None, Some(&donor.0), &candidate)
            .await
            .is_err()
    );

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
        let operation = Uuid::new_v4();
        let resend = || player_post(&app, &token, endpoint.clone(), operation, payload.clone());
        let (first, duplicate) = tokio::join!(resend(), resend());
        for response in [first.unwrap(), duplicate.unwrap()] {
            let status = response.status();
            let receipt: Value = serde_json::from_slice(
                &axum::body::to_bytes(response.into_body(), 8192)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(status, StatusCode::ACCEPTED, "{}", receipt["title"]);
            assert_eq!(receipt["operationId"], operation.to_string());
            let stored = control_jobs::get_by_operation(&pool, operation)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(receipt["id"], stored.id.to_string());
        }
        if kind == ControlJobKind::AdRollback {
            let job = control_jobs::get_by_operation(&pool, operation)
                .await
                .unwrap()
                .unwrap();
            // Block only this fixture's Stop request until retirement commits.
            // This reproduces a slow submit without a hook in the application.
            let mut gate = pool.begin().await.unwrap();
            sqlx::query(r#"SELECT id FROM "TrafficCaptureReconcileState" WHERE id=1 FOR UPDATE"#)
                .fetch_one(&mut *gate)
                .await
                .unwrap();
            let (finish, signal) = tokio::sync::watch::channel(false);
            let supervisor = control_jobs::start(state.clone(), signal);
            wait_for_rollback(&pool, job.id, RollbackStage::Prepared).await;
            stop.send_replace(true);
            tokio::time::timeout(Duration::from_secs(30), &mut capture)
                .await
                .unwrap()
                .unwrap();
            stop.send_replace(false);
            let started = tokio::time::Instant::now();
            // Inject latency beyond the old two-second margin. Never use
            // elapsed time as evidence that the job has changed state.
            tokio::time::sleep(Duration::from_secs(4)).await;
            gate.rollback().await.unwrap();
            wait_for_rollback(&pool, job.id, RollbackStage::WaitingForCapture).await;
            crate::services::ad::reset_fixture::advance_withdrawn_service_round(&pool, 49).await;
            eprintln!("Rollback queued for capture after {:?}", started.elapsed());
            capture =
                crate::services::traffic::start_capture_reconciler(state.clone(), stop.subscribe());
            let completed = control_jobs::wait_for_terminal(&pool, job.id, Duration::from_secs(60))
                .await
                .unwrap();
            assert_eq!(
                completed.status,
                control_jobs::ControlJobStatus::Succeeded,
                "{:?}",
                completed.error
            );
            assert_eq!(completed.operation_id, operation);
            assert_eq!(completed.requested_generation, 2);
            assert_eq!(completed.result.unwrap()["reset"], true);
            eprintln!("Original rollback completed after {:?}", started.elapsed());
            finish.send_replace(true);
            supervisor.await.unwrap();
        } else {
            let job = control_jobs::claim_next(&pool, kind, Duration::from_secs(120))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(job.model.operation_id, operation);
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
        }
        let live = LiveService(check_service(&pool, 900041, reference, config).await);
        assert_eq!(
            check_service(&pool, 900042, &digest, &original).await,
            peer.0
        );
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
    // Repair one stopped service after rollback without disturbing its peer.
    let restored = &services.last().unwrap().0;
    docker(&["stop", "-t", "1", restored]);
    assert_eq!(provision().await.unwrap(), (1, 0));
    let repaired = LiveService(check_service(&pool, 900041, &digest, &original).await);
    assert_ne!(&repaired.0, restored);
    assert_eq!(
        check_service(&pool, 900042, &digest, &original).await,
        peer.0
    );
    stop.send_replace(true);
    capture.await.unwrap();
    pool.close().await;
    fixture.cleanup().await;
}
