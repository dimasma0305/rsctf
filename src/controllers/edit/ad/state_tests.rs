use std::sync::{atomic::Ordering, Arc};

use axum::extract::{Path, State};
use sea_orm::SqlxPostgresConnector;
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::types::Json;

use super::*;
use crate::app_state::{AppState, SharedState};
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::models::internal::configs::AppConfig;
use crate::services::cache::InMemoryCache;
use crate::services::container::NoopContainerManager;
use crate::services::token::TokenService;
use crate::storage::LocalBlobStorage;
use crate::utils::enums::Role;

const SERVICE_COUNT: i32 = 8;

async fn operator_test_pool() -> sqlx::PgPool {
    let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
        .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .expect("connect operator-console test database");
    sqlx::raw_sql(
        r#"
        CREATE TEMP TABLE "Games" (
          id INTEGER PRIMARY KEY,
          ad_scoring_paused BOOLEAN NOT NULL,
          ad_scoring_paused_at TIMESTAMPTZ NULL,
          ad_control_revision BIGINT NOT NULL,
          start_time_utc TIMESTAMPTZ NOT NULL,
          end_time_utc TIMESTAMPTZ NOT NULL,
          ad_scoring_start_round INTEGER,
          practice_mode BOOLEAN NOT NULL DEFAULT FALSE
        );
        CREATE TEMP TABLE "GameManagers" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          user_id UUID NOT NULL
        );
        CREATE TEMP TABLE "AdRounds" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          number INTEGER NOT NULL,
          start_time_utc TIMESTAMPTZ NOT NULL,
          end_time_utc TIMESTAMPTZ NOT NULL
        );
        CREATE TEMP TABLE "Participations" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          status SMALLINT NOT NULL
        );
        CREATE TEMP TABLE "GameChallenges" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          "Type" SMALLINT NOT NULL
        );
        CREATE TEMP TABLE "AdTeamServices" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          participation_id INTEGER NOT NULL,
          challenge_id INTEGER NOT NULL
        );
        CREATE TEMP TABLE "AdCheckResults" (
          id INTEGER PRIMARY KEY,
          team_service_id INTEGER NOT NULL,
          status SMALLINT NOT NULL,
          checked_at TIMESTAMPTZ NOT NULL,
          sla_credit DOUBLE PRECISION DEFAULT 0.0
        );
        CREATE TEMP TABLE "AdFlags" (
          id INTEGER PRIMARY KEY,
          round_id INTEGER NOT NULL,
          team_service_id INTEGER NOT NULL,
          flag TEXT NOT NULL
        );
        CREATE TEMP TABLE "KothControlResults" (
          id INTEGER PRIMARY KEY,
          game_id INTEGER NOT NULL,
          challenge_id INTEGER NOT NULL,
          checked_at TIMESTAMPTZ NOT NULL,
          status SMALLINT NOT NULL,
          ad_round_id INTEGER NOT NULL,
          confirmed_participation_id INTEGER NULL,
          cycle_id BIGINT NULL,
          token_window_attempt INTEGER NOT NULL
        );
        "#,
    )
    .execute(&pool)
    .await
    .expect("create operator-console fixture tables");
    sqlx::raw_sql(crate::migrations::OPERATOR_LATEST_INDEX_SQL)
        .execute(&pool)
        .await
        .expect("install operator-console latest-row indexes");
    sqlx::raw_sql(crate::migrations::OPERATOR_LATEST_INDEX_SQL)
        .execute(&pool)
        .await
        .expect("operator-console latest-row indexes are idempotent");
    pool
}

async fn sla_audit_fixture() -> (
    crate::services::ad::scoring::test_fixture::AdScoringFixture,
    SharedState,
    uuid::Uuid,
) {
    let fixture = crate::services::ad::scoring::test_fixture::ad_scoring_fixture().await;
    let actor = uuid::Uuid::from_u128(0x11);
    sqlx::query(r#"UPDATE "AspNetUsers" SET security_stamp=$2, role=$3 WHERE id=$1"#)
        .bind(actor)
        .bind(ordinary_user(actor).security_stamp)
        .bind(Role::User as i16)
        .execute(&fixture.pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "GameManagers"(game_id,user_id) VALUES (900001,$1)"#)
        .bind(actor)
        .execute(&fixture.pool)
        .await
        .unwrap();
    sqlx::query(
        r#"UPDATE "AdCheckResults" SET status=2, flag_verified=FALSE,
        sla_credit=0, message='private-checker-error' WHERE id=902042"#,
    )
    .execute(&fixture.pool)
    .await
    .unwrap();
    let st = operator_state(fixture.pool.clone());
    (fixture, st, actor)
}

async fn original_checks(pool: &sqlx::PgPool) -> Value {
    sqlx::query_scalar(r#"SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM "AdCheckResults" x"#)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn sla_review_is_reversible_preserves_all_verdicts_and_rebuilds_live_and_settled_standings() {
    use crate::services::ad::scoring::{build_ad_scoreboard, AdScoreboard};
    use axum::http::StatusCode;
    let (fixture, st, actor) = sla_audit_fixture().await;
    let scope = (900001, 900042, 4);
    let preview = |reason: &str| {
        ad_preview_sla(
            State(st.clone()),
            ordinary_user(actor),
            Path(scope),
            axum::Json(serde_json::from_value(serde_json::json!({"reason":reason})).unwrap()),
        )
    };
    let apply = |input: &Value| {
        ad_apply_sla(
            State(st.clone()),
            ordinary_user(actor),
            Path(scope),
            axum::Json(serde_json::from_value(input.clone()).unwrap()),
        )
    };
    let now = chrono::Utc::now();
    let live = now - chrono::Duration::minutes(2);
    let board = |at| build_ad_scoreboard(&fixture.pool, fixture.game_id, false, at);
    let team_sla = |b: &AdScoreboard, id| {
        b.teams
            .iter()
            .find(|t| t.participation_id == id)
            .unwrap()
            .sla_rate
    };
    let checks = original_checks(&fixture.pool).await;
    let start = board(live).await.unwrap();
    let settled = board(now).await.unwrap();
    assert!(settled.fully_settled);
    assert_eq!(team_sla(&start, 900022), 6.5 / 8.0);
    assert_eq!(team_sla(&settled, 900022), 6.5 / 8.0);
    let proposed = serde_json::to_value(preview("PlatformOutage").await.unwrap().data).unwrap();
    assert!(!proposed.to_string().contains("private-checker"));
    assert_eq!(proposed["excluded"], true);
    assert_eq!(proposed["previouslyExcluded"], false);
    assert_eq!(proposed["verdict"], "Offline");
    assert_eq!(proposed["participationId"], 900022);
    assert_eq!(proposed["challengeId"], 900031);
    assert_eq!(team_sla(&board(now).await.unwrap(), 900022), 6.5 / 8.0);
    let token = &proposed["confirmation"];
    let (first, second) = tokio::join!(apply(token), apply(token));
    assert_ne!(first.is_ok(), second.is_ok(), "{first:?} {second:?}");
    assert_eq!(
        apply(token).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    let history = ad_service_history(
        State(st.clone()),
        ordinary_user(actor),
        Path((900001, 900042)),
        axum::extract::Query(serde_json::from_value(serde_json::json!({})).unwrap()),
    )
    .await
    .unwrap()
    .data;
    let history = serde_json::to_value(history).unwrap();
    let round = &history["rounds"][4];
    assert_eq!(round["number"], 4);
    assert_eq!(round["verdict"], "Offline");
    assert_eq!(round["exclusionReason"], "PlatformOutage");
    assert_eq!(round["excluded"], true);
    let mut admin = ordinary_user(uuid::Uuid::from_u128(0x12));
    admin.role = Role::Admin;
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1,security_stamp=$2 WHERE id=$3"#)
        .bind(admin.role as i16)
        .bind(&admin.security_stamp)
        .bind(admin.id)
        .execute(&fixture.pool)
        .await
        .unwrap();
    let verdict = AdOverrideCheckModel {
        new_status: "Ok".into(),
        note: None,
    };
    assert_eq!(
        ad_override_check(
            State(st.clone()),
            AdminUser(admin),
            Path((900001, 902042)),
            axum::Json(verdict)
        )
        .await
        .unwrap_err()
        .status(),
        StatusCode::CONFLICT
    );
    for at in [live, now] {
        let corrected = board(at).await.unwrap();
        assert_eq!(team_sla(&corrected, 900022), 1.0);
        assert_eq!(team_sla(&corrected, 900021), team_sla(&start, 900021));
        assert_eq!(
            serde_json::to_value(corrected.evidence).unwrap(),
            serde_json::to_value(&settled.evidence).unwrap()
        );
    }
    assert_eq!(original_checks(&fixture.pool).await, checks);
    let restore = serde_json::to_value(preview("ReviewReversed").await.unwrap().data).unwrap();
    assert_eq!(restore["previouslyExcluded"], true);
    assert_eq!(restore["excluded"], false);
    apply(&restore["confirmation"]).await.unwrap();
    assert_eq!(original_checks(&fixture.pool).await, checks);
    assert_eq!(team_sla(&board(live).await.unwrap(), 900022), 6.5 / 8.0);
    assert_eq!(
        serde_json::to_value(board(now).await.unwrap().teams).unwrap(),
        serde_json::to_value(settled.teams).unwrap()
    );
    let audit: Vec<(i64, bool, String)> = sqlx::query_as(
        r#"
        SELECT revision,excluded,reason FROM "AdSlaDecisions" d
         JOIN "AdCheckResults" x USING (round_id,team_service_id)
         WHERE x.id=902042 AND actor_id=$1 AND original_status=x.status
           AND d.checked_at=x.checked_at AND d.sla_credit=x.sla_credit
           AND d.flag_verified=x.flag_verified AND d.delivered AND d.attempts=1
         ORDER BY revision"#,
    )
    .bind(actor)
    .fetch_all(&fixture.pool)
    .await
    .unwrap();
    assert_eq!(
        audit,
        vec![
            (1, true, "PlatformOutage".into()),
            (2, false, "ReviewReversed".into())
        ]
    );
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn sla_review_refuses_wrong_scope_stale_proof_player_downtime_and_revoked_organizer() {
    use axum::http::StatusCode;
    let (fixture, st, actor) = sla_audit_fixture().await;
    let scope = (900001, 900042, 4);
    let preview = |path| {
        ad_preview_sla(
            State(st.clone()),
            ordinary_user(actor),
            Path(path),
            axum::Json(
                serde_json::from_value(serde_json::json!({"reason":"CheckerFault"})).unwrap(),
            ),
        )
    };
    let apply = |input: &Value| {
        ad_apply_sla(
            State(st.clone()),
            ordinary_user(actor),
            Path(scope),
            axum::Json(serde_json::from_value(input.clone()).unwrap()),
        )
    };
    assert_eq!(
        preview((900002, 900042, 4)).await.unwrap_err().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        preview((900001, 900099, 4)).await.unwrap_err().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        preview((900001, 900041, 4)).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    let proposal = serde_json::to_value(preview(scope).await.unwrap().data).unwrap();
    let token = &proposal["confirmation"];
    let mut altered = token.clone();
    altered["reason"] = serde_json::json!("DeliveryFault");
    assert_eq!(
        apply(&altered).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    sqlx::query(r#"UPDATE "AdCheckResults" SET message='changed' WHERE id=902042"#)
        .execute(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        apply(token).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    for (status, message, credit) in [
        (2, "player service replacement in progress", Some(0.0)),
        (4, "automatic", Some(0.0)),
        (3, "pending", None),
    ] {
        sqlx::query(
            r#"UPDATE "AdCheckResults" SET status=$1,message=$2,sla_credit=$3 WHERE id=902042"#,
        )
        .bind(status as i16)
        .bind(message)
        .bind(credit)
        .execute(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(
            preview(scope).await.unwrap_err().status(),
            StatusCode::CONFLICT
        );
    }
    sqlx::query(
        r#"UPDATE "AdCheckResults" SET status=2,message=NULL,sla_credit=0 WHERE id=902042"#,
    )
    .execute(&fixture.pool)
    .await
    .unwrap();
    let fresh = serde_json::to_value(preview(scope).await.unwrap().data).unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET security_stamp='revoked' WHERE id=$1"#)
        .bind(actor)
        .execute(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        apply(&fresh["confirmation"]).await.unwrap_err().status(),
        StatusCode::FORBIDDEN
    );
    sqlx::query(r#"DELETE FROM "GameManagers" WHERE user_id=$1"#)
        .bind(actor)
        .execute(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        apply(&fresh["confirmation"]).await.unwrap_err().status(),
        StatusCode::FORBIDDEN
    );
    let count: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "AdSlaDecisions""#)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    fixture.cleanup().await;
}

async fn seed_live_projection(pool: &sqlx::PgPool) {
    sqlx::raw_sql(
        r#"INSERT INTO "Games" VALUES (
             1, FALSE, NULL, 0, '2026-08-27 08:00:00+00', '2026-08-27 10:00:00+00'
           );
           INSERT INTO "AdRounds" VALUES
             (17, 1, 41, '2026-08-27 08:00:00+00', '2026-08-27 08:00:05+00');"#,
    )
    .execute(pool)
    .await
    .expect("seed game and round");
    sqlx::query(r#"INSERT INTO "GameChallenges" VALUES (11, 1, $1)"#)
        .bind(ChallengeType::AttackDefense as i16)
        .execute(pool)
        .await
        .expect("seed A&D challenge");
    sqlx::query(
        r#"INSERT INTO "Participations"
           SELECT n, 1, $1 FROM generate_series(1, $2) n"#,
    )
    .bind(ParticipationStatus::Accepted as i16)
    .bind(SERVICE_COUNT)
    .execute(pool)
    .await
    .expect("seed accepted participations");
    sqlx::query(
        r#"INSERT INTO "AdTeamServices"
           SELECT n, 1, n, 11 FROM generate_series(1, $1) n"#,
    )
    .bind(SERVICE_COUNT)
    .execute(pool)
    .await
    .expect("seed accepted A&D services");
    sqlx::query(
        r#"INSERT INTO "AdFlags"
           SELECT n, 17, n, 'flag-' || n FROM generate_series(1, $1) n"#,
    )
    .bind(SERVICE_COUNT)
    .execute(pool)
    .await
    .expect("seed current flags");
}

async fn append_check_history(pool: &sqlx::PgPool, first: i32, last: i32) {
    sqlx::query(
        r#"INSERT INTO "AdCheckResults" (id, team_service_id, status, checked_at)
           SELECT service * 1000000 + tick,
                  service,
                  (tick % 4)::smallint,
                  '2026-08-27 00:00:00+00'::timestamptz
                    + make_interval(secs => tick::double precision / 1000.0)
             FROM generate_series(1, $1) service
            CROSS JOIN generate_series($2, $3) tick"#,
    )
    .bind(SERVICE_COUNT)
    .bind(first)
    .bind(last)
    .execute(pool)
    .await
    .expect("append checker history");
}

fn index_work(plan: &Value, index_name: &str) -> Vec<(f64, f64)> {
    fn count(value: Option<&Value>) -> f64 {
        value.and_then(Value::as_f64).unwrap_or(0.0)
    }

    let mut found = Vec::new();
    fn visit(value: &Value, index_name: &str, found: &mut Vec<(f64, f64)>) {
        match value {
            Value::Object(object) => {
                if object.get("Index Name").and_then(Value::as_str) == Some(index_name) {
                    let rows = count(object.get("Actual Rows"));
                    let loops = count(object.get("Actual Loops"));
                    found.push((rows, loops));
                }
                object
                    .values()
                    .for_each(|child| visit(child, index_name, found));
            }
            Value::Array(values) => values
                .iter()
                .for_each(|child| visit(child, index_name, found)),
            _ => {}
        }
    }
    visit(plan, index_name, &mut found);
    found
}

async fn explain_latest(pool: &sqlx::PgPool) -> Value {
    let explain = format!(
        "EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, FORMAT JSON) {}",
        LATEST_AD_CHECKS_SQL
    );
    let service_ids: Vec<i32> = (1..=SERVICE_COUNT).collect();
    let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(&explain)
        .bind(service_ids)
        .fetch_one(pool)
        .await
        .expect("explain latest-result lookup");
    plan
}

fn operator_state(pool: sqlx::PgPool) -> SharedState {
    AppState::new(
        SqlxPostgresConnector::from_sqlx_postgres_pool(pool),
        Arc::new(AppConfig::default()),
        Arc::new(InMemoryCache::new()),
        Arc::new(LocalBlobStorage::new(
            std::env::temp_dir().join("rsctf-operator-console-read-test"),
        )),
        TokenService::new("0123456789abcdef0123456789abcdef", 60),
        Arc::new(NoopContainerManager),
    )
}

fn ordinary_user(id: uuid::Uuid) -> CurrentUser {
    CurrentUser {
        id,
        role: Role::User,
        name: "operator-read-test".to_string(),
        security_stamp: "operator-read-test-stamp".to_string(),
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn service_history_is_scoped_paginated_and_redacts_checker_and_job_text() {
    let fixture = crate::services::ad::scoring::test_fixture::ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let st = operator_state(pool.clone());
    let actor = uuid::Uuid::new_v4();
    let read = |role, game, service, before: Option<i32>| {
        let mut user = ordinary_user(actor);
        user.role = role;
        ad_service_history(
            State(st.clone()),
            user,
            Path((game, service)),
            axum::extract::Query(
                serde_json::from_value(serde_json::json!({"beforeRound":before})).unwrap(),
            ),
        )
    };
    assert_eq!(
        read(Role::User, 900001, 900041, None)
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::FORBIDDEN
    );
    assert_eq!(
        read(Role::Admin, 900002, 900041, None)
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::NOT_FOUND
    );
    assert_eq!(
        read(Role::Admin, 900001, 900041, Some(0))
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::BAD_REQUEST
    );

    sqlx::raw_sql(r#"
        UPDATE "AdCheckResults" SET status=1,message='private-checker-text'
          WHERE team_service_id=900041 AND round_id=900108;
        UPDATE "AdCheckResults" SET status=4,sla_credit=0.0,flag_verified=FALSE
          WHERE team_service_id=900041 AND round_id=900107;
        UPDATE "AdCheckResults" SET sla_credit=NULL,flag_verified=FALSE
          WHERE team_service_id=900041 AND round_id=900106;
        INSERT INTO "ControlPlaneJobs"
          (id,operation_id,kind,game_id,challenge_id,scope_key,fingerprint,status,input,error,
           created_at_utc,finished_at_utc)
        SELECT gen_random_uuid(),gen_random_uuid(),action,900001,900031,'ad-service:900041','fixture',
               3,'{"info":"private-operation-input"}','private-runtime-error',
               start_time_utc + offset_seconds * interval '1 second',
               start_time_utc + (offset_seconds+4) * interval '1 second'
          FROM "AdRounds" CROSS JOIN (VALUES ('AdActivate',-1), ('AdRollback',8), ('AdReset',17))
               AS x(action,offset_seconds) WHERE id=900108;
    "#).execute(pool).await.unwrap();
    let history = read(Role::Admin, 900001, 900041, None).await.unwrap().data;
    let serialized = serde_json::to_string(&history).unwrap();
    assert!(!serialized.contains("private-"));
    let history = serde_json::to_value(history).unwrap();
    let rows = history["rounds"].as_array().unwrap();
    assert_eq!(rows[0]["reason"], "UnexpectedResponse");
    assert_eq!(rows[0]["canReviewSla"], true);
    assert_eq!(rows[1]["canReviewSla"], false);
    assert_eq!(rows[2]["canReviewSla"], false);
    assert_eq!(rows[0]["changes"][0]["kind"], "AdReset");
    assert_eq!(rows[0]["changes"][1]["kind"], "AdRollback");
    assert_eq!(rows[0]["changes"][2]["kind"], "AdActivate");
    assert!(rows[0]["changes"][2]["finishedAt"].is_i64());
    assert_eq!(rows[1]["changes"].as_array().unwrap().len(), 1);
    assert_eq!(rows[1]["excluded"], true);
    assert_eq!(rows[2]["verdict"], "Checking");
    assert!(rows[2]["checkedAt"].is_null());
    let peer =
        serde_json::to_value(read(Role::Admin, 900001, 900042, None).await.unwrap().data).unwrap();
    assert_eq!(peer["rounds"][0]["changes"], serde_json::json!([]));
    assert_eq!(peer["rounds"][0]["verdict"], "Ok");
    assert_eq!(peer["rounds"][0]["canReviewSla"], false);
    sqlx::raw_sql(r#"
        INSERT INTO "AdRounds"(id,game_id,number,start_time_utc,end_time_utc,finalized)
        SELECT 900100+n,900001,n,now()+(n-40)*interval '1 minute',now()+(n-39)*interval '1 minute',TRUE
        FROM generate_series(9,25) n;
    "#).execute(pool).await.unwrap();
    let first =
        serde_json::to_value(read(Role::Admin, 900001, 900041, None).await.unwrap().data).unwrap();
    assert_eq!(first["rounds"].as_array().unwrap().len(), 20);
    assert_eq!(first["beforeRound"], 6);
    let rest = serde_json::to_value(
        read(Role::Admin, 900001, 900041, Some(6))
            .await
            .unwrap()
            .data,
    )
    .unwrap();
    assert_eq!(rest["rounds"][0]["number"], 5);
    assert!(rest["beforeRound"].is_null());
    drop(st);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn latest_verdict_work_and_live_query_count_stay_bounded_as_history_grows() {
    let pool = operator_test_pool().await;
    seed_live_projection(&pool).await;
    append_check_history(&pool, 1, 5_000).await;
    sqlx::raw_sql(r#"VACUUM (ANALYZE) "AdCheckResults""#)
        .execute(&pool)
        .await
        .expect("analyze initial checker history");

    let service_ids: Vec<i32> = (1..=SERVICE_COUNT).collect();
    let first = latest_ad_checks(&pool, &service_ids)
        .await
        .expect("load initial latest checks");
    assert_eq!(first.len(), SERVICE_COUNT as usize);
    assert!(first.values().all(|row| row.last_check_id.is_some()));
    let first_plan = explain_latest(&pool).await;
    let first_work = index_work(&first_plan, "ix_adcheckresults_service_latest");
    assert_eq!(first_work, vec![(1.0, SERVICE_COUNT as f64)]);

    append_check_history(&pool, 5_001, 25_000).await;
    sqlx::raw_sql(r#"VACUUM (ANALYZE) "AdCheckResults""#)
        .execute(&pool)
        .await
        .expect("analyze long checker history");
    let latest = latest_ad_checks(&pool, &service_ids)
        .await
        .expect("load latest checks after history growth");
    assert!(latest
        .values()
        .all(|row| row.last_check_id.is_some_and(|id| id % 1_000_000 == 25_000)));
    let long_plan = explain_latest(&pool).await;
    let long_work = index_work(&long_plan, "ix_adcheckresults_service_latest");
    assert_eq!(
        long_work, first_work,
        "history growth changed latest-row work"
    );

    AD_LIVE_QUERY_EXECUTIONS.store(0, Ordering::Relaxed);
    let (game, cells) = load_ad_live_projection(&pool, 1)
        .await
        .expect("load compact live projection");
    assert_eq!(game.current_round, Some(41));
    assert_eq!(game.start_round, None);
    assert!(!game.practice_mode);
    assert_eq!(game.control_revision, 0);
    assert_eq!(cells.len(), SERVICE_COUNT as usize);
    assert_eq!(
        AD_LIVE_QUERY_EXECUTIONS.load(Ordering::Relaxed),
        AD_LIVE_STATE_QUERY_COUNT
    );
    assert!(cells.iter().all(|cell| cell.current_flag.is_some()));

    let manager_id = uuid::Uuid::new_v4();
    let outsider_id = uuid::Uuid::new_v4();
    let state = operator_state(pool.clone());
    let denied = ad_engine_metadata(State(state.clone()), ordinary_user(outsider_id), Path(1))
        .await
        .expect_err("a non-manager cannot discover configured engines");
    assert_eq!(denied.status(), axum::http::StatusCode::FORBIDDEN);
    let denied_live = ad_live_state(State(state.clone()), ordinary_user(outsider_id), Path(1))
        .await
        .expect_err("a non-manager cannot read live service evidence");
    assert_eq!(denied_live.status(), axum::http::StatusCode::FORBIDDEN);
    sqlx::query(r#"INSERT INTO "GameManagers" VALUES (1, 1, $1)"#)
        .bind(manager_id)
        .execute(&pool)
        .await
        .expect("grant game-manager access");
    let permitted = ad_engine_metadata(State(state.clone()), ordinary_user(manager_id), Path(1))
        .await
        .expect("the game manager may read engine metadata");
    assert!(permitted.data.has_attack_defense);
    assert!(!permitted.data.has_koth);
    let permitted_live = ad_live_state(State(state), ordinary_user(manager_id), Path(1))
        .await
        .expect("the game manager may read live service evidence");
    assert_eq!(permitted_live.data.services.len(), SERVICE_COUNT as usize);

    // A pending check supersedes a previous verdict, but has no override target.
    // A completed infrastructure error can have the same status and zero credit.
    sqlx::query(
        r#"INSERT INTO "AdCheckResults" (id, team_service_id, status, checked_at, sla_credit)
           VALUES (9000001, 1, 3, '2026-08-28', NULL),
                  (9000002, 2, 3, '2026-08-28', 0.0)"#,
    )
    .execute(&pool)
    .await
    .expect("add provisional and completed checks");
    let snapshot = latest_ad_checks(&pool, &[1, 2, 99]).await.expect("grid");
    sqlx::query(r#"UPDATE "Games" SET ad_scoring_start_round = 41 WHERE id = 1"#)
        .execute(&pool)
        .await
        .expect("start official scoring");
    let (scored, live) = load_ad_live_projection(&pool, 1).await.expect("delta");
    assert_eq!(scored.start_round, Some(41));
    for (service, id, label) in [(1, None, "Checking"), (2, Some(9000002), "InternalError")] {
        let cell = live
            .iter()
            .find(|c| c.ad_team_service_id == service)
            .expect("service");
        let row = &snapshot[&service];
        for (actual_id, status) in [
            (row.last_check_id, row.last_check_status),
            (cell.last_check_id, cell.last_check_status),
        ] {
            assert_eq!(actual_id, id);
            assert_eq!(
                operator_check_label(actual_id, status).as_deref(),
                Some(label)
            );
        }
    }
    let missing = &snapshot[&99];
    assert_eq!(
        operator_check_label(missing.last_check_id, missing.last_check_status),
        None
    );
}
