//! Two teams and three stateless smoke services. Never point this test at
//! finals data. The original puzzle artifacts are not required by the fixture.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::app_state::SharedState;
use crate::services::ad::scoring::{build_ad_scoreboard, AdScoreboard};
use chrono::Utc;
use sqlx::PgPool;
use std::collections::BTreeMap;

const GAME: i32 = 900001;
const DEPLOY: i32 = 900041;
const ROLLBACK: i32 = 900044;
const RESET: i32 = 900045;

/// A replacement may already exist when a later assertion fails. Resolve
/// only this fixture's random operation within the disposable Docker scope.
struct Replacement(Uuid);

impl Replacement {
    fn containers(&self) -> Vec<String> {
        let scope = docker_installation_scope();
        let result = Command::new("docker")
            .args([
                "ps",
                "-aq",
                "--no-trunc",
                "--filter",
                &format!("label=rsctf.scope={scope}"),
                "--filter",
                &format!("label=rsctf.operation=ad-reset:{}", self.0),
            ])
            .output();
        let Ok(output) = result else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|id| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Replacement {
    fn drop(&mut self) {
        for id in self.containers() {
            if Command::new("docker")
                .args(["inspect", "-f", "{{json .Mounts}}", &id])
                .output()
                .is_ok_and(|result| result.status.success() && result.stdout.as_slice() == b"[]\n")
            {
                let _ = Command::new("docker").args(["rm", "-f", &id]).output();
            }
        }
    }
}

async fn seed(pool: &PgPool, digest: &str) -> Uuid {
    let captain = cycle::register_service_with_recipe(
        pool,
        digest,
        digest,
        8080,
        Some("FROM rsctf-starter\nCOPY src/revision /app/revision\n"),
    )
    .await;
    sqlx::raw_sql(r#"
        BEGIN;
        SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "Games" SET start_time_utc=now()+interval '5 minutes',
          ad_tick_seconds=180,ad_getflag_window_fraction=0.05,ad_min_grace_period_seconds=1
          WHERE id=900001;
        UPDATE "GameChallenges" SET title='Field Notes' WHERE id=900031;
        INSERT INTO "GameChallenges"
          SELECT (jsonb_populate_record(NULL::"GameChallenges",
            to_jsonb(ch)||jsonb_build_object('id',c.id,'title',c.title))).*
          FROM "GameChallenges" ch CROSS JOIN
            (VALUES (900032,'Relay Vault v3'),(900033,'Settlement Committee')) c(id,title)
          WHERE ch.id=900031;
        INSERT INTO "AdPatchStarters" (challenge_id,tree_id,archive,build_dockerfile,
             share_deployed_zips,allow_starter_download,starter_download_after_unlock)
          SELECT c.id,s.tree_id,s.archive,s.build_dockerfile,c.id<>900033,c.id<>900033,c.id=900033
          FROM "AdPatchStarters" s CROSS JOIN (VALUES(900032),(900033)) c(id)
          WHERE s.challenge_id=900031;
        INSERT INTO "AdTeamServices" (id,game_id,participation_id,challenge_id,host,port,status)
          SELECT s.id,900001,s.team,s.challenge,'',8080,0
          FROM (VALUES (900043,900021,900032),(900044,900022,900032),
                       (900045,900021,900033),(900046,900022,900033)) s(id,team,challenge);
        INSERT INTO "AdFlags"(round_id,team_service_id,flag,planted_at,checker_qualified,service_weight)
          SELECT r.id,s.id,'flag{'||lpad((r.number*10+s.id-900040)::text,32,'0')||'}',r.start_time_utc,TRUE,1.0
          FROM "AdRounds" r CROSS JOIN "AdTeamServices" s
          WHERE r.game_id=900001 AND s.id BETWEEN 900043 AND 900046;
        INSERT INTO "AdCheckResults"(round_id,team_service_id,status,checked_at,sla_credit,flag_verified)
          SELECT round_id,team_service_id,0,planted_at+interval '2 seconds',1.0,TRUE
          FROM "AdFlags" WHERE team_service_id BETWEEN 900043 AND 900046;
        INSERT INTO "AdFlagDeliveryResults"(round_id,team_service_id,delivery_kind,delivered,attempts,completed_at)
          SELECT round_id,team_service_id,'External',TRUE,1,planted_at+interval '1 second'
          FROM "AdFlags" WHERE team_service_id BETWEEN 900043 AND 900046;
        UPDATE "Games" SET start_time_utc=now()-interval '2 hours' WHERE id=900001;
        INSERT INTO "UserParticipations"(user_id,game_id,team_id,participation_id)
          SELECT captain_id,900001,id,900022 FROM "Teams" WHERE id=900012;
        INSERT INTO "IdentityObservations"
          (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source,observed_at_utc)
          SELECT captain_id,900001,id,900022,'Fingerprint',decode(repeat('b',64),'hex'),'fixture','GameJoin',now()
          FROM "Teams" WHERE id=900012;
        INSERT INTO "AdPatchUnlocks" VALUES(900041),(900044),(900045) ON CONFLICT DO NOTHING;
        COMMIT;
    "#).execute(pool).await.unwrap();
    captain
}

#[derive(sqlx::FromRow)]
struct Endpoint {
    id: i32,
    host: String,
    port: i32,
    container_id: String,
}

async fn endpoints(pool: &PgPool) -> BTreeMap<i32, Endpoint> {
    let rows: Vec<Endpoint> = sqlx::query_as(
        r#"SELECT id,host,port,container_id FROM "AdTeamServices"
           WHERE game_id=$1 AND host<>'' AND port>0 AND published_image_backend=container_id"#,
    )
    .bind(GAME)
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 6);
    rows.into_iter().map(|row| (row.id, row)).collect()
}

async fn submit(
    app: &axum::Router,
    token: &str,
    path: String,
    payload: Option<Value>,
) -> (Uuid, Uuid) {
    let operation = Uuid::new_v4();
    for attempt in 0..3 {
        let response = player_post(app, token, path.clone(), operation, payload.clone())
            .await
            .unwrap();
        if response.status() == StatusCode::SERVICE_UNAVAILABLE && attempt < 2 {
            let delay: u64 = response.headers()["retry-after"]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!((1..=10).contains(&delay));
            tokio::time::sleep(Duration::from_secs(delay)).await;
            continue;
        }
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let receipt: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 8192)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(receipt["operationId"], operation.to_string());
        return (receipt["id"].as_str().unwrap().parse().unwrap(), operation);
    }
    unreachable!()
}

async fn completed(pool: &PgPool, (id, operation): (Uuid, Uuid)) {
    let receipt = control_jobs::wait_for_terminal(pool, id, Duration::from_secs(90))
        .await
        .unwrap();
    assert_eq!(receipt.status, control_jobs::ControlJobStatus::Succeeded);
    assert_eq!(receipt.operation_id, operation);
    assert_eq!(receipt.result.unwrap()["reset"], true);
    let replay = control_jobs::get_by_operation(pool, operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(replay.id, id);
}

async fn cross_tick(state: &SharedState, jobs: [(Uuid, Uuid); 3]) -> i32 {
    let pool = state.pg();
    let ids = jobs.map(|receipt| receipt.0);
    let mut gate = pool.begin().await.unwrap();
    sqlx::query(r#"SELECT id FROM "TrafficCaptureReconcileState" WHERE id=1 FOR UPDATE"#)
        .fetch_one(&mut *gate)
        .await
        .unwrap();
    let (stop, signal) = tokio::sync::watch::channel(false);
    let supervisor = control_jobs::start(state.clone(), signal);
    // Respect both gameplay slots. Two jobs have retired their endpoints, the
    // third is queued. The game lock is free for the real round transition.
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let (pending,withdrawn,failed): (i64,i64,i64) = sqlx::query_as(
                r#"SELECT count(*) FILTER (WHERE j.status=0),
                    count(*) FILTER (WHERE j.status=1 AND s.host='' AND s.port=0
                      AND s.container_id=j.input->>'retiredBackendId'
                      AND j.input @> '{"resetPrepared":true,"preparedRoundId":900108}'),
                    count(*) FILTER (WHERE j.status>=2)
                   FROM "ControlPlaneJobs" j JOIN "AdTeamServices" s ON s.id=(j.input->>'serviceId')::integer
                   WHERE j.id=ANY($1)"#)
                .bind(&ids[..]).fetch_one(pool).await.unwrap();
            assert_eq!(failed,0);
            if (pending,withdrawn)==(1,2) { break; }
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
    }).await.unwrap();
    let tick = ad_engine::prepare_round(
        &state.db,
        GAME,
        Some(ad_engine::RoundCursor {
            id: 900108,
            number: 8,
        }),
        None,
        Utc::now(),
    )
    .await
    .unwrap();
    assert!(tick.created);
    assert_eq!((tick.number, tick.flags.len()), (9, 6));
    // Capture is blocked before the stop request, with no owner outage or
    // timeout. Both withdrawn services belong to player actions. The third
    // operation must not count as downtime while it is only queued.
    let interruptions: (i64, i64) = sqlx::query_as(
        r#"SELECT count(*) FILTER (WHERE j.status=1 AND r.status=$3 AND r.sla_credit=0.0),
                  count(*) FILTER (WHERE j.status=0 AND r.sla_credit IS NULL)
             FROM "ControlPlaneJobs" j JOIN "AdCheckResults" r
               ON r.team_service_id=(j.input->>'serviceId')::integer AND r.round_id=$1
            WHERE j.id=ANY($2)"#,
    )
    .bind(tick.id)
    .bind(&ids[..])
    .bind(ad_engine::AdCheckStatus::Offline as i16)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(interruptions, (2, 1));
    gate.rollback().await.unwrap();
    tokio::join!(
        completed(pool, jobs[0]),
        completed(pool, jobs[1]),
        completed(pool, jobs[2])
    );
    let refreshed: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM "ControlPlaneJobs" WHERE id=ANY($1)
           AND (input->>'preparedRoundId')::integer=$2 AND status=2"#,
    )
    .bind(&ids[..])
    .bind(tick.id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(refreshed, 3);
    // Check the replacement flag before the scheduler can deliver it a
    // second time. Publication must be safe even if that delivery is late.
    for &service in &[DEPLOY, ROLLBACK, RESET] {
        let (backend, flag): (String, String) = sqlx::query_as(
            r#"SELECT s.container_id,f.flag FROM "AdFlags" f JOIN "AdTeamServices" s
               ON s.id=f.team_service_id WHERE s.id=$1 AND f.round_id=$2"#,
        )
        .bind(service)
        .bind(tick.id)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_file_only_flag(&backend, &flag);
    }
    // Keep the executor up for the scheduler's resumed provisioning pass.
    let game = crate::services::game_config::load_game(state, GAME)
        .await
        .unwrap();
    assert!(
        crate::services::cron::finish_prepared_tick_for_test(state, &game, tick.id)
            .await
            .unwrap()
    );
    stop.send_replace(true);
    supervisor.await.unwrap();
    tick.id
}

fn compare_standings(live: &AdScoreboard, settled: &AdScoreboard) {
    assert!(!live.fully_settled && settled.fully_settled);
    assert_eq!((live.latest_round, settled.latest_round), (9, 9));
    assert_eq!((live.teams.len(), settled.teams.len()), (2, 2));
    for team in &live.teams {
        let final_team = settled
            .teams
            .iter()
            .find(|t| t.team_id == team.team_id)
            .unwrap();
        assert_eq!(team.rank, final_team.rank);
        assert_eq!((team.services.len(), final_team.services.len()), (3, 3));
        assert!((team.projected_total - final_team.settled_total).abs() < 1e-8);
        let mut total = 0.0;
        for id in [900031, 900032, 900033] {
            let projected = team.services.iter().find(|s| s.challenge_id == id).unwrap();
            let actual = final_team
                .services
                .iter()
                .find(|s| s.challenge_id == id)
                .unwrap();
            assert!((projected.projected_points - actual.settled_points).abs() < 1e-8);
            assert_eq!(projected.capture_count, actual.capture_count);
            assert!((projected.sla_rate - actual.sla_rate).abs() < 1e-8);
            // Eight healthy checks followed by exactly one player interruption
            // on each replaced service. Check the absolute result as well as parity.
            let replaced = matches!(
                (team.participation_id, id),
                (900021, 900031 | 900033) | (900022, 900032)
            );
            let expected_sla = if replaced { 8.0 / 9.0 } else { 1.0 };
            assert!((actual.sla_rate - expected_sla).abs() < 1e-8);
            total += actual.settled_points;
        }
        assert!((total - final_team.settled_total).abs() < 1e-8);
    }
}

async fn check_scores(state: &SharedState, tick: i32) {
    let pool = state.pg();
    // Tick 8 checks were already complete when the jobs were admitted.
    // The queued operation retires the third service before its tick 9 check.
    // The other two interruptions were recorded when the round opened.
    let verdicts: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT count(*) FILTER (WHERE round_id=900108 AND status=0 AND sla_credit=1.0),
           count(*) FILTER (WHERE round_id=$1 AND status=0 AND sla_credit=1.0),
           count(*) FILTER (WHERE round_id=$1 AND status=$2 AND sla_credit=0.0
             AND team_service_id=ANY($3))
          FROM "AdCheckResults""#,
    )
    .bind(tick)
    .bind(ad_engine::AdCheckStatus::Offline as i16)
    .bind(&[DEPLOY, ROLLBACK, RESET][..])
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(verdicts, (6, 3, 3));
    let live = build_ad_scoreboard(pool, GAME, false, Utc::now())
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "Games" SET end_time_utc=clock_timestamp() WHERE id=900001"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert!(
        ad_engine::finalize_ended_round_checks(&state.db, state.cache.as_ref(), GAME, 0)
            .await
            .unwrap()
    );
    let settled = build_ad_scoreboard(pool, GAME, false, Utc::now())
        .await
        .unwrap();
    compare_standings(&live, &settled);
    let repeated = build_ad_scoreboard(pool, GAME, true, Utc::now())
        .await
        .unwrap();
    compare_standings(&live, &repeated);
}

async fn candidate(pool: &PgPool, service: i32) -> String {
    sqlx::query_scalar(
        r#"SELECT local_image_ref FROM "AdPatchCandidates"
      WHERE service_id=$1 AND revision=1 AND local_image_ref IN (config_digest,manifest_digest)"#,
    )
    .bind(service)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL, a registry-pinned stateless smoke image and the confined native builder"]
async fn finals_concurrent_zip_replacements_across_one_tick() {
    let digest = std::env::var("RSCTF_NATIVE_PATCH_TEST_DIGEST").unwrap();
    assert!(crate::services::challenge_images::is_repository_digest(
        &digest
    ));
    let original = docker(&["image", "inspect", "--format", "{{.Id}}", &digest]);
    let fixture = ad_scoring_fixture().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(16)
        .connect_with((*fixture.pool.connect_options()).clone())
        .await
        .unwrap();
    let state = docker_state(&pool);
    let first = seed(&pool, &digest).await;
    let second: Uuid = sqlx::query_scalar(
        r#"UPDATE "AspNetUsers" SET role=$1,security_stamp='second-test'
           WHERE id=(SELECT captain_id FROM "Teams" WHERE id=900012) RETURNING id"#,
    )
    .bind(Role::User as i16)
    .fetch_one(&pool)
    .await
    .unwrap();
    let player = state
        .token
        .issue(first, Role::User, "fixture-one", "kind-test")
        .unwrap();
    let peer = state
        .token
        .issue(second, Role::User, "fixture-two", "second-test")
        .unwrap();
    let app = super::super::super::router().with_state(state.clone());
    let (stop_capture, signal) = tokio::sync::watch::channel(false);
    let capture = crate::services::traffic::start_capture_reconciler(state.clone(), signal);
    let game = crate::services::game_config::load_game(&state, GAME)
        .await
        .unwrap();
    let provisioned = crate::services::ad::provision::ensure_ad_containers(
        &state, &game, None, false, false, false, None,
    )
    .await
    .unwrap();
    assert_eq!(provisioned, (6, 0));
    let cleanup: Vec<_> = endpoints(&pool)
        .await
        .into_values()
        .map(|endpoint| LiveService(endpoint.container_id))
        .collect();
    let (activate_path, activate_attempt, _deployment_tag) =
        build_candidate(&state, &app, &player, 900031, DEPLOY, b"field-notes\n").await;
    let (previous_path, previous_attempt, _previous_tag) =
        build_candidate(&state, &app, &peer, 900032, ROLLBACK, b"relay-vault\n").await;
    // Establish a real previous-image receipt for the second team.
    let previous = submit(
        &app,
        &peer,
        format!("{previous_path}/activate"),
        Some(json!({"service":ROLLBACK,"attempt":previous_attempt})),
    )
    .await;
    let rollback_source = Replacement(previous.1);
    let (stop, signal) = tokio::sync::watch::channel(false);
    let supervisor = control_jobs::start(state.clone(), signal);
    completed(&pool, previous).await;
    stop.send_replace(true);
    supervisor.await.unwrap();
    let before = endpoints(&pool).await;
    assert_eq!(
        rollback_source.containers(),
        [before[&ROLLBACK].container_id.clone()]
    );
    let prior_image = candidate(&pool, ROLLBACK).await;
    assert_eq!(
        check_service(&pool, ROLLBACK, &prior_image, &prior_image).await,
        before[&ROLLBACK].container_id
    );
    let next = candidate(&pool, DEPLOY).await;
    assert_ne!(next, prior_image);
    let (deployment, rollback, reset) = tokio::join!(
        submit(
            &app,
            &player,
            format!("{activate_path}/activate"),
            Some(json!({"service":DEPLOY,"attempt":activate_attempt}))
        ),
        submit(
            &app,
            &peer,
            format!("/api/Game/{GAME}/Ad/Services/{ROLLBACK}/Rollback"),
            None
        ),
        submit(
            &app,
            &player,
            format!("/api/Game/{GAME}/Ad/Services/{RESET}/Reset"),
            None
        ),
    );
    let changes = [
        (DEPLOY, Replacement(deployment.1)),
        (ROLLBACK, Replacement(rollback.1)),
        (RESET, Replacement(reset.1)),
    ];
    let tick = cross_tick(&state, [deployment, rollback, reset]).await;
    let after = endpoints(&pool).await;
    for (id, replacement) in &changes {
        assert_eq!(replacement.containers(), [after[id].container_id.clone()]);
        assert!(docker(&[
            "ps",
            "-aq",
            "--no-trunc",
            "--filter",
            &format!("id={}", before[id].container_id)
        ])
        .is_empty());
    }
    for (id, current) in &after {
        let old = &before[id];
        assert_eq!((&old.host, old.port), (&current.host, current.port));
        assert_eq!(
            old.container_id != current.container_id,
            [DEPLOY, ROLLBACK, RESET].contains(id)
        );
        let (reference, config) = if *id == DEPLOY {
            (&next, &next)
        } else {
            (&digest, &original)
        };
        assert_eq!(
            check_service(&pool, *id, reference, config).await,
            current.container_id
        );
    }
    assert_eq!(candidate(&pool, ROLLBACK).await, prior_image);
    assert_eq!(candidate(&pool, DEPLOY).await, next);
    check_scores(&state, tick).await;
    stop_capture.send_replace(true);
    capture.await.unwrap();
    drop(changes);
    drop(cleanup);
    pool.close().await;
    fixture.cleanup().await;
}
