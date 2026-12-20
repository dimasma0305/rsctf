//! Constructing a router runs every controller's route registration, and axum
//! panics on conflicting routes. This test builds the full merged router (and
//! each controller in isolation), so route collisions are caught in CI without
//! needing a database or a running server.

#[test]
fn api_router_builds_without_route_conflicts() {
    // Panics here (E.g. "Overlapping method route") if any two routes collide.
    let _ = rsctf::server::api_router();
    let _ = rsctf::server::web_api_router();
    let _ = rsctf::server::stateful_api_router();
}

#[test]
fn each_controller_router_builds() {
    let _ = rsctf::controllers::account::router();
    let _ = rsctf::controllers::team::router();
    let _ = rsctf::controllers::game::router();
    let _ = rsctf::controllers::game::web_router();
    let _ = rsctf::controllers::edit::router();
    let _ = rsctf::controllers::admin::router();
    let _ = rsctf::controllers::info::router();
    let _ = rsctf::controllers::assets::router();
    let _ = rsctf::controllers::api_token::router();
    let _ = rsctf::controllers::workers::router();
    let _ = rsctf::controllers::workers::public_router();
    let _ = rsctf::controllers::game::ad::router();
    let _ = rsctf::controllers::game::ad::web_router();
    let _ = rsctf::controllers::game::ad::stateful_router();
    let _ = rsctf::controllers::game::koth::router();
    let _ = rsctf::controllers::game::koth::web_router();
    let _ = rsctf::controllers::game::koth::stateful_router();
    let _ = rsctf::controllers::admin::ad::router();
    let _ = rsctf::hubs::monitor::router();
    let _ = rsctf::hubs::user::router();
    let _ = rsctf::hubs::admin::router();
}

#[cfg(test)]
mod challenge_audit_archive_route {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use sea_orm::SqlxPostgresConnector;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;
    use uuid::Uuid;

    use rsctf::app_state::{AppState, SharedState};
    use rsctf::models::internal::configs::{AppConfig, RuntimeRole};
    use rsctf::services::cache::InMemoryCache;
    use rsctf::services::container::NoopContainerManager;
    use rsctf::services::token::TokenService;
    use rsctf::storage::LocalBlobStorage;

    fn test_state() -> SharedState {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
            .unwrap();
        let database = SqlxPostgresConnector::from_sqlx_postgres_pool(pool);
        let root = std::env::temp_dir().join(format!(
            "rsctf-audit-archive-route-{}",
            Uuid::new_v4().simple()
        ));
        let mut config = AppConfig::default();
        config.runtime_role = RuntimeRole::All;
        AppState::new(
            database,
            Arc::new(config),
            Arc::new(InMemoryCache::new()),
            Arc::new(LocalBlobStorage::new(root)),
            TokenService::new("0123456789abcdef0123456789abcdef", 60),
            Arc::new(NoopContainerManager),
        )
    }

    async fn get(path: &str) -> axum::response::Response {
        rsctf::controllers::edit::router()
            .with_state(test_state())
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn retained_source_download_is_case_exact_and_rejects_anonymous_users() {
        let exact = get("/api/edit/games/7/challenges/11/auditarchive").await;
        assert_eq!(exact.status(), StatusCode::UNAUTHORIZED);

        let wrong_case = get("/api/edit/games/7/challenges/11/AuditArchive").await;
        assert_eq!(wrong_case.status(), StatusCode::NOT_FOUND);
    }
}

#[cfg(test)]
mod route_ownership {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use sea_orm::SqlxPostgresConnector;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;
    use uuid::Uuid;

    use rsctf::app_state::{AppState, SharedState};
    use rsctf::models::internal::configs::{AppConfig, RuntimeRole};
    use rsctf::services::cache::InMemoryCache;
    use rsctf::services::container::NoopContainerManager;
    use rsctf::services::token::TokenService;
    use rsctf::storage::LocalBlobStorage;

    const LEGACY: &str = "/api/edit/games/17/ad/koth/23/recover";
    const STATEFUL: &str = "/api/stateful/edit/games/17/ad/koth/23/recover";
    const CONTEXT: &str = "/api/v1/koth/games/17/challenges/23/context";
    const OBSERVATIONS: &str = "/api/v1/koth/games/17/challenges/23/observations";
    const CAPABILITY: &str = "/api/v1/koth/capability/authenticate";

    use rsctf::models::internal::configs::RuntimeRouting;

    fn test_state(role: RuntimeRole) -> SharedState {
        with_routing(role, RuntimeRouting::Direct)
    }

    fn with_routing(role: RuntimeRole, routing: RuntimeRouting) -> SharedState {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
            .unwrap();
        let database = SqlxPostgresConnector::from_sqlx_postgres_pool(pool);
        let root = std::env::temp_dir().join(format!(
            "rsctf-koth-recovery-route-{}",
            Uuid::new_v4().simple()
        ));
        let mut config = AppConfig::default();
        config.runtime_role = role;
        config.runtime_routing = routing;
        AppState::new(
            database,
            Arc::new(config),
            Arc::new(InMemoryCache::new()),
            Arc::new(LocalBlobStorage::new(root)),
            TokenService::new("0123456789abcdef0123456789abcdef", 60),
            Arc::new(NoopContainerManager),
        )
    }

    async fn post(
        router: axum::Router<SharedState>,
        role: RuntimeRole,
        path: &str,
    ) -> axum::response::Response {
        request(router, role, Method::POST, path).await
    }

    async fn request(
        router: axum::Router<SharedState>,
        role: RuntimeRole,
        method: Method,
        path: &str,
    ) -> axum::response::Response {
        router
            .with_state(test_state(role))
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn control_routing_partitions_handlers_and_rejects_unowned_requests() {
        let web = rsctf::server::build_web_router(with_routing(
            RuntimeRole::Web,
            RuntimeRouting::Control,
        ));
        let owner = rsctf::server::build_stateful_router(with_routing(
            RuntimeRole::Control,
            RuntimeRouting::Control,
        ));
        let direct = rsctf::server::build_stateful_router(test_state(RuntimeRole::Control));
        let status = |router: axum::Router, method: Method, path: &'static str| async move {
            router
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap()
                .status()
        };
        for (method, path) in [
            (Method::POST, "/api/exercise/3/container"),
            (Method::GET, "/api/admin/instances"),
            (Method::PUT, "/api/admin/participation/5"),
            (Method::POST, "/api/edit/games/7/challenges/11/approve"),
            (Method::PUT, "/api/edit/games/7/challenges/11/patch-starter"),
        ] {
            assert_eq!(
                status(web.clone(), method.clone(), path).await,
                StatusCode::NOT_FOUND,
                "{path}"
            );
            assert_eq!(
                status(direct.clone(), method.clone(), path).await,
                StatusCode::NOT_FOUND,
                "{path}"
            );
            assert_eq!(
                status(owner.clone(), method, path).await,
                StatusCode::SERVICE_UNAVAILABLE,
                "{path}"
            );
        }
        // Deletes require control even where reads and updates stay on web.
        for path in ["/api/team/5", "/api/edit/games/5", "/api/admin/teams/5"] {
            assert_eq!(
                status(web.clone(), Method::DELETE, path).await,
                StatusCode::METHOD_NOT_ALLOWED,
                "{path}"
            );
            assert_eq!(
                status(owner.clone(), Method::DELETE, path).await,
                StatusCode::SERVICE_UNAVAILABLE,
                "{path}"
            );
            assert_eq!(
                status(web.clone(), Method::PUT, path).await,
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
        }
        assert_eq!(
            status(owner, Method::GET, "/api/admin/errors").await,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn web_exposes_only_the_legacy_method_preserving_redirect() {
        let legacy = post(
            rsctf::controllers::game::koth::web_router(),
            RuntimeRole::Web,
            LEGACY,
        )
        .await;
        assert_eq!(legacy.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(legacy.headers()[header::LOCATION], STATEFUL);

        let fixed = post(
            rsctf::controllers::game::koth::web_router(),
            RuntimeRole::Web,
            STATEFUL,
        )
        .await;
        assert_eq!(fixed.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn privileged_and_monolithic_routers_own_both_recovery_paths() {
        for (router, role) in [
            (
                rsctf::controllers::game::koth::stateful_router(),
                RuntimeRole::Control,
            ),
            (rsctf::controllers::game::koth::router(), RuntimeRole::All),
        ] {
            for path in [LEGACY, STATEFUL] {
                let response = post(router.clone(), role, path).await;
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
            }
        }
    }

    #[tokio::test]
    async fn control_router_owns_the_managed_target_callback_surface() {
        let router = rsctf::controllers::game::koth::stateful_router();
        for (method, path) in [
            (Method::GET, CONTEXT),
            (Method::POST, OBSERVATIONS),
            (Method::POST, CAPABILITY),
        ] {
            let response = request(router.clone(), RuntimeRole::Control, method, path).await;
            assert_ne!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert_ne!(response.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
        }
    }
}
