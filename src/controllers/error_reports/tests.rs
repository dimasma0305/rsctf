#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::services::error_inbox::{capture, store};
use crate::{
    app_state::{AppState, SharedState},
    models::internal::configs::AppConfig,
    utils::{enums::Role, test_database::TestDatabase},
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    routing::get,
    Json, Router,
};
use sea_orm_migration::MigratorTrait;
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;
mod challenge;

async fn fixture() -> (TestDatabase, SharedState, Router, String, String) {
    let db = TestDatabase::new("error_http").await;
    let database = sea_orm::SqlxPostgresConnector::from_sqlx_postgres_pool(db.pool.clone());
    // Separate test schemas share the database-wide pg_trgm installation.
    static MIGRATIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let guard = MIGRATIONS.lock().await;
    crate::migrations::Migrator::up(&database, None)
        .await
        .unwrap();
    drop(guard);
    let mut config = AppConfig::default();
    config.jwt_secret = "0123456789abcdef0123456789abcdef".into();
    let state = AppState::new(
        database,
        Arc::new(config),
        Arc::new(crate::services::cache::InMemoryCache::new()),
        Arc::new(crate::storage::LocalBlobStorage::new(std::env::temp_dir())),
        crate::services::token::TokenService::new("0123456789abcdef0123456789abcdef", 3600),
        Arc::new(crate::services::container::NoopContainerManager),
    );
    let mut tokens = Vec::new();
    for (role, name) in [(Role::Admin, "administrator"), (Role::User, "participant")] {
        let id = Uuid::new_v4();
        sqlx::query(r#"INSERT INTO "AspNetUsers" (id,user_name,email_confirmed,phone_number_confirmed,two_factor_enabled,
            lockout_enabled,access_failed_count,role,ip,last_signed_in_utc,last_visited_utc,register_time_utc,
            bio,real_name,std_number,exercise_visible,security_stamp)
            VALUES($1,$2,true,false,false,false,0,$3,'',now(),now(),now(),'','','',true,'stamp')"#)
            .bind(id).bind(name).bind(role as i16).execute(state.pg()).await.unwrap();
        tokens.push(state.token.issue(id, role, name, "stamp").unwrap());
    }
    let app = Router::new()
        .merge(crate::controllers::admin::router())
        .merge(crate::controllers::error_reports::router())
        .route("/healthz", get(crate::services::health::readiness))
        .merge(crate::controllers::game::router())
        .route(
            "/fixture/{id}",
            get(|| async {
                crate::utils::error::AppError::internal("flag{secret} password=private /host/path")
            }),
        )
        .route(
            "/expected",
            get(|| async { crate::utils::error::AppError::Forbidden }),
        )
        .route(
            "/success",
            get(|| async { Json(serde_json::json!({"ok":true})) }),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            capture::middleware,
        ))
        .with_state(state.clone());
    (db, state, app, tokens.remove(0), tokens.remove(0))
}
fn request(
    method: &str,
    path: &str,
    token: Option<&str>,
    session: Uuid,
    body: serde_json::Value,
) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("x-rsctf-error-session", session.to_string())
        .header(capture::HEADER, "ERR-00000000-0000-0000-0000-000000000000");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    request.body(Body::from(body.to_string())).unwrap()
}
#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn http_references_privacy_feedback_and_admin_authorization() {
    let (db, state, app, admin, user) = fixture().await;
    let session = Uuid::new_v4();
    let response = app
        .clone()
        .oneshot(request(
            "GET",
            "/fixture/private?token=secret",
            Some(&user),
            session,
            serde_json::Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response.headers().get(capture::REPORTED_HEADER).unwrap(),
        "1"
    );
    let reference = response
        .headers()
        .get(capture::HEADER)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    assert_ne!(reference, "ERR-00000000-0000-0000-0000-000000000000");
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["reference"], reference);
    assert!(json.get("trace").is_none());
    assert!(json.get("site").is_none());
    assert!(!String::from_utf8_lossy(&body).contains("secret"));
    let mut receiver = state.error_inbox.test_receiver().unwrap();
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.route, "/fixture/{id}");
    assert_eq!(event.code, "InternalFailure");
    let trace = serde_json::to_value(&event.context.trace).unwrap();
    assert_eq!(trace["method"], "GET");
    assert_eq!(trace["httpStatus"], 500);
    assert_eq!(trace["cause"], "Internal");
    assert!(trace["elapsedMs"].is_u64());
    assert!(trace["site"].is_string());
    for forbidden in ["private", "secret", "token", "flag{", ".rs", "/host/"] {
        assert!(!trace.to_string().contains(forbidden));
    }
    store::write_batch(state.pg(), &[event]).await.unwrap();
    let issue: Uuid = sqlx::query_scalar(r#"SELECT id FROM "ErrorIssues" LIMIT 1"#)
        .fetch_one(state.pg())
        .await
        .unwrap();
    for token in [None, Some(user.as_str())] {
        for method in ["GET", "PATCH"] {
            let response = app
                .clone()
                .oneshot(request(
                    method,
                    &format!("/api/admin/errors/{issue}"),
                    token,
                    session,
                    serde_json::json!({"status":"Resolved"}),
                ))
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                if token.is_none() {
                    StatusCode::UNAUTHORIZED
                } else {
                    StatusCode::FORBIDDEN
                }
            );
        }
    }
    for path in ["/expected", "/success"] {
        let response = app
            .clone()
            .oneshot(request("GET", path, None, session, serde_json::Value::Null))
            .await
            .unwrap();
        assert!(response.headers().contains_key(capture::HEADER));
        assert!(!response.headers().contains_key(capture::REPORTED_HEADER));
    }
    assert!(receiver.try_recv().is_err());
    for (token, status) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(user.as_str()), StatusCode::FORBIDDEN),
        (Some(admin.as_str()), StatusCode::OK),
    ] {
        let response = app
            .clone()
            .oneshot(request(
                "GET",
                "/api/admin/errors",
                token,
                session,
                serde_json::Value::Null,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    let feedback = serde_json::json!({"reference":reference.trim_start_matches("ERR-"),"trying":"view challenge","expected":"details","contact":false});
    let mut contact = feedback.clone();
    contact["contact"] = serde_json::json!(true);
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/errors/feedback",
            None,
            session,
            contact,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    for (token, identity, status) in [
        (None, session, StatusCode::NO_CONTENT),
        (Some(user.as_str()), Uuid::new_v4(), StatusCode::NOT_FOUND),
        (Some(user.as_str()), session, StatusCode::NO_CONTENT),
    ] {
        let response = app
            .clone()
            .oneshot(request(
                "POST",
                "/api/errors/feedback",
                token,
                identity,
                feedback.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
    let detail = app
        .clone()
        .oneshot(request(
            "GET",
            &format!(
                "/api/admin/errors/{issue}?reference={}",
                reference.trim_start_matches("ERR-")
            ),
            Some(&admin),
            session,
            serde_json::Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(detail.status(), StatusCode::OK);
    let detail: serde_json::Value =
        serde_json::from_slice(&to_bytes(detail.into_body(), 16_384).await.unwrap()).unwrap();
    assert_eq!(detail["feedback"].as_array().unwrap().len(), 1);
    assert_eq!(
        detail["feedback"][0]["reference"],
        reference.trim_start_matches("ERR-")
    );
    assert_eq!(detail["feedback"][0]["trying"], "view challenge");
    assert_eq!(detail["occurrences"].as_array().unwrap().len(), 1);
    assert_eq!(detail["occurrences"][0]["trace"], trace);
    assert!(detail["occurrences"][0]["context"].get("trace").is_none());
    let valid =
        serde_json::json!({"code":"ReactFailure","route":"Game","browser":"Firefox","os":"Linux"});
    let response = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/errors/report",
            None,
            session,
            valid.clone(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let report: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(report["accepted"], true);
    let mut invalid = valid;
    invalid["stack"] = serde_json::json!("flag{private}");
    let response = app
        .oneshot(request(
            "POST",
            "/api/errors/report",
            None,
            session,
            invalid,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    drop(state);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn rollout_diagnostics_distinguish_resources_and_only_suppress_draining() {
    let (db, state, app, _, _) = fixture().await;
    let session = Uuid::new_v4();
    let mut receiver = state.error_inbox.test_receiver().unwrap();
    let probe = || {
        app.clone().oneshot(request(
            "GET",
            "/healthz",
            None,
            session,
            serde_json::Value::Null,
        ))
    };
    let starting = probe().await.unwrap();
    assert_eq!(starting.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(receiver.try_recv().unwrap().code, "HttpServerFailure");
    state.readiness.begin_shutdown();
    let drain = probe().await.unwrap();
    assert_eq!(drain.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        to_bytes(drain.into_body(), 64).await.unwrap(),
        "shutting down"
    );
    assert!(receiver.try_recv().is_err());
    let mut events = Vec::new();
    for (code, kind) in [
        ("AssetLoadFailure", "style"),
        ("AssetLoadFailure", "image"),
        ("DynamicChunkFailure", "script"),
        ("RuntimeScriptFailure", "script"),
    ] {
        let payload = serde_json::json!({"code":code,"route":"Other","browser":"Chromium","os":"Windows","release":"0.0.1",
            "assetKind":kind,"sameOrigin":true,"hashedStaticAsset":true,"extensionOrigin":false});
        let post = |value| {
            app.clone()
                .oneshot(request("POST", "/api/errors/report", None, session, value))
        };
        assert_eq!(
            post(payload.clone()).await.unwrap().status(),
            StatusCode::ACCEPTED
        );
        let event = receiver.try_recv().unwrap();
        assert_eq!(event.code, code);
        assert_eq!(
            event.context.document_release,
            Some(crate::services::error_inbox::DocumentRelease::Previous)
        );
        events.push(event);
        for field in ["assetKind", "sameOrigin", "url", "documentRelease", "stack"] {
            let mut bad = payload.clone();
            bad[field] = serde_json::json!("invalid/private");
            assert_eq!(
                post(bad).await.unwrap().status(),
                StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }
    store::write_batch(state.pg(), &events).await.unwrap();
    let distinct: i64 = sqlx::query_scalar(
        r#"SELECT count(DISTINCT fingerprint) FROM "ErrorIssues" WHERE source='Browser'"#,
    )
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(distinct, 4);
    let post_frame = |frame| {
        let payload = serde_json::json!({
            "code": "ReactFailure", "route": "Game", "browser": "Firefox",
            "os": "Linux", "frames": [frame]
        });
        app.clone().oneshot(request(
            "POST",
            "/api/errors/report",
            None,
            session,
            payload,
        ))
    };
    let injected = serde_json::json!({
        "line": 4, "column": 8, "source": {"file":"web/src/App.tsx","component":"Forged"}
    });
    assert_eq!(
        post_frame(injected).await.unwrap().status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut frame = serde_json::json!({"line":4,"column":8,"assetId":"private/path"});
    assert_eq!(
        post_frame(frame.clone()).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    frame["assetId"] = serde_json::json!("a".repeat(32));
    let response = post_frame(frame).await.unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let receipt: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024).await.unwrap()).unwrap();
    let event = receiver.try_recv().unwrap();
    assert_eq!(
        receipt,
        serde_json::json!({"accepted":true, "reference":format!("ERR-{}", event.id)})
    );
    // Missing client build metadata cannot inherit the receiving server's identity.
    assert!(event.context.frames[0].asset_id.is_none());
    assert!(receiver.try_recv().is_err());
    drop(state);
    db.close().await;
}
