//! Real route authorization and PostgreSQL responses for covered contracts.
use crate::{
    app_state::AppState, middlewares::privilege_authentication::CurrentUser,
    models::internal::configs::AppConfig, utils::enums::Role,
};
use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use sea_orm::SqlxPostgresConnector;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn covered_routes_keep_anonymous_and_wrong_event_managers_out() {
    let db = crate::utils::test_database::TestDatabase::new("contract_auth").await;
    sqlx::raw_sql(
        r#"CREATE TABLE "Games" (id INTEGER PRIMARY KEY);
        CREATE TABLE "GameChallenges" (id INTEGER PRIMARY KEY, game_id INT, title TEXT);
        CREATE TABLE "Participations" (id INTEGER PRIMARY KEY, game_id INT, team_id INT);
        CREATE TABLE "Teams" (id INTEGER PRIMARY KEY, name TEXT);
        INSERT INTO "Teams" VALUES (3, 'QA');
        INSERT INTO "Participations" VALUES (4,1,3);
        INSERT INTO "GameChallenges" VALUES (5,1,'Notes');
        CREATE TABLE "GameManagers" (id SERIAL PRIMARY KEY, game_id INTEGER, user_id UUID);
        INSERT INTO "Games" VALUES (1), (2);"#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::raw_sql(crate::migrations::CONTROL_JOBS_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::raw_sql(crate::migrations::CONTROL_JOB_CANCELLATION_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::raw_sql(crate::migrations::m0393_error_inbox::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobs" (id, kind, scope_key, game_id, operation_id, fingerprint)
        VALUES ($1, 'BuildBatch', 'game:1', 1, $1, $2)"#,
    )
    .bind(id)
    .bind("a".repeat(64))
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobOperations" (operation_id, job_id) VALUES ($1, $1)"#,
    )
    .bind(id)
    .execute(&db.pool)
    .await
    .unwrap();
    let manager = Uuid::new_v4();
    sqlx::raw_sql(
        r#"INSERT INTO "ControlPlaneJobs"
           (id, kind, scope_key, game_id, challenge_id, operation_id, fingerprint,
            input, status, created_at_utc, finished_at_utc, error)
           SELECT gen_random_uuid(), 'AdReset', 'ad-service:' || n, g, 5, gen_random_uuid(),
                  repeat('b',64), '{"participationId":4,"private":"hidden"}', s,
                  now() - n * interval '1 second', CASE WHEN s >= 2 THEN now() END, 'internal'
           FROM (VALUES (1,1,2),(2,1,1),(3,2,3)) AS sample(n,g,s)"#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let outsider = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "GameManagers" (game_id, user_id) VALUES (1, $1), (2, $2)"#)
        .bind(manager)
        .bind(outsider)
        .execute(&db.pool)
        .await
        .unwrap();
    let root = std::env::temp_dir().join(format!("contract-auth-{id}"));
    let state = AppState::new(
        SqlxPostgresConnector::from_sqlx_postgres_pool(db.pool.clone()),
        Arc::new(AppConfig::default()),
        Arc::new(crate::services::cache::InMemoryCache::new()),
        Arc::new(crate::storage::LocalBlobStorage::new(root.clone())),
        crate::services::token::TokenService::new("0123456789abcdef0123456789abcdef", 60),
        Arc::new(crate::services::container::NoopContainerManager),
    );
    let router = crate::controllers::edit::router().with_state(state);
    for (method, uri) in [
        (Method::GET, "/api/edit/games/1/ad/ResetJobs".into()),
        (Method::GET, format!("/api/edit/jobs/{id}")),
        (Method::GET, format!("/api/edit/jobs/operations/{id}")),
        (Method::POST, format!("/api/edit/jobs/{id}")),
    ] {
        for (user, expected) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some(outsider), StatusCode::FORBIDDEN),
        ] {
            let mut request = Request::builder()
                .method(method.clone())
                .uri(&uri)
                .body(Body::empty())
                .unwrap();
            if let Some(id) = user {
                request.extensions_mut().insert(CurrentUser {
                    id,
                    role: Role::User,
                    name: "fixture".into(),
                    security_stamp: "fixture".into(),
                });
            }
            let response = router.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), expected, "{method} {uri}");
            let body: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 16_384).await.unwrap())
                    .unwrap();
            assert_eq!(body["status"], expected.as_u16());
        }
    }
    for (user, role) in [(manager, Role::User), (Uuid::new_v4(), Role::Admin)] {
        for (skip, status) in [(0, "Running"), (1, "Succeeded")] {
            let mut request = Request::builder()
                .uri(format!(
                    "/api/edit/games/1/ad/ResetJobs?skip={skip}&count=1"
                ))
                .body(Body::empty())
                .unwrap();
            request.extensions_mut().insert(CurrentUser {
                id: user,
                role,
                name: "fixture".into(),
                security_stamp: "fixture".into(),
            });
            let response = router.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let data = to_bytes(response.into_body(), 16_384).await.unwrap();
            let page: serde_json::Value = serde_json::from_slice(&data).unwrap();
            assert_eq!(page["hasMore"], skip == 0);
            assert_eq!(page["jobs"].as_array().unwrap().len(), 1);
            let job = &page["jobs"][0];
            assert_eq!(job["status"], status);
            assert_eq!(job["team"], "QA");
            assert_eq!(job["challenge"], "Notes");
            assert!(job["createdAtUtc"].is_i64());
            assert_eq!(job["finishedAtUtc"].is_null(), skip == 0);
            assert_eq!(job.as_object().unwrap().len(), 6);
        }
        let mut request = Request::builder()
            .uri(format!("/api/edit/jobs/{id}"))
            .body(Body::empty())
            .unwrap();
        request.extensions_mut().insert(CurrentUser {
            id: user,
            role,
            name: "fixture".into(),
            security_stamp: "fixture".into(),
        });
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16_384).await.unwrap()).unwrap();
        assert_eq!(body["id"], id.to_string());
        assert_eq!(
            body["status"], "Queued",
            "rejected cancellation must leave the job queued"
        );
        assert!(body["createdAtUtc"].is_i64());
    }
    drop(router);
    db.close().await;
    if root.exists() {
        tokio::fs::remove_dir_all(root).await.unwrap();
    }
}
