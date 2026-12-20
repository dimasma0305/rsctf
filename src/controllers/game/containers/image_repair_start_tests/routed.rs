//! Routed lifecycle through the normal HTTP middleware, PostgreSQL and Docker.
use super::*;
use crate::models::internal::configs::{RuntimeRole, RuntimeRouting};
use crate::services::ad_vpn;
use crate::services::container::{
    capacity::{store, CapacityGatedDockerManager, LocalCapacity, Reservation},
    docker_installation_scope, ContainerManager, NoopContainerManager,
};
use axum::{
    body::{to_bytes, Body},
    http::{Method, Request},
    response::Response,
    Router,
};
use std::time::Duration;
use tower::ServiceExt;

const CAPACITY: LocalCapacity = LocalCapacity {
    slots: Some(1),
    cpu_millis: Some(1000),
    memory_bytes: 256 << 20,
};

fn replica(st: &SharedState, role: RuntimeRole) -> SharedState {
    let mut config = (*st.config).clone();
    config.runtime_role = role;
    config.runtime_routing = RuntimeRouting::Control;
    let manager: Arc<dyn ContainerManager> = match role {
        RuntimeRole::Web => Arc::new(NoopContainerManager),
        RuntimeRole::Control => Arc::new(CapacityGatedDockerManager::with_capacity(
            DockerContainerManager::connect().unwrap(),
            st.pg().clone(),
            CAPACITY,
        )),
        _ => unreachable!(),
    };
    let token = TokenService::new(&config.jwt_secret, 600);
    AppState::new(
        st.db.clone(),
        Arc::new(config),
        Arc::new(InMemoryCache::new()),
        st.storage.clone(),
        token,
        manager,
    )
}

struct Owner {
    app: Router,
    state: SharedState,
    stop: tokio::sync::watch::Sender<bool>,
    capture: tokio::task::JoinHandle<()>,
    monitor: tokio::task::JoinHandle<()>,
}

impl Owner {
    async fn start(st: &SharedState) -> Self {
        let state = replica(st, RuntimeRole::Control);
        ad_vpn::acquire_instance_lease(&state.db).await.unwrap();
        let monitor = ad_vpn::start_instance_lease_monitor();
        let (stop, signal) = tokio::sync::watch::channel(false);
        let capture = crate::services::traffic::start_capture_reconciler(state.clone(), signal);
        state.readiness.wait_for_capture_restore().await;
        let app = crate::server::build_stateful_router(state.clone());
        state.readiness.mark_ready();
        Self {
            app,
            state,
            stop,
            capture,
            monitor,
        }
    }

    async fn stop(self) {
        self.state.readiness.begin_shutdown();
        self.stop.send_replace(true);
        tokio::time::timeout(Duration::from_secs(30), self.capture)
            .await
            .unwrap()
            .unwrap();
        ad_vpn::release_instance_lease().await.unwrap();
        self.monitor.await.unwrap();
    }
}

async fn send(
    app: &Router,
    url: &str,
    token: Option<&str>,
    op: Uuid,
    expected: Option<Uuid>,
) -> Response {
    let mut request = match expected {
        Some(id) => Request::builder()
            .method(Method::DELETE)
            .uri(format!("{url}?expectedContainerId={id}")),
        None => Request::post(url),
    }
    .header("x-rsctf-operation-id", op.to_string());
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn runtimes(operation: Uuid) -> Vec<String> {
    use bollard::container::ListContainersOptions;
    use std::collections::HashMap;
    bollard::Docker::connect_with_local_defaults()
        .unwrap()
        .list_containers(Some(ListContainersOptions::<String> {
            all: true,
            filters: HashMap::from([(
                "label".into(),
                vec![format!("rsctf.operation=player-container:{operation}")],
            )]),
            ..Default::default()
        }))
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.id.unwrap())
        .collect()
}

pub(super) async fn exercise(
    st: &SharedState,
    actor: &CurrentUser,
    game: i32,
    challenge: i32,
    operation: Uuid,
) -> AppResult<RequestResponse<ContainerInfoModel>> {
    let path = format!("/api/game/{game}/container/{challenge}");
    let key = &st.config.jwt_secret;
    let tokens = TokenService::new(key, 600);
    let bearer = tokens.issue(actor.id, actor.role, &actor.name, &actor.security_stamp)?;
    let token = Some(bearer.as_str());
    let web = crate::server::build_web_router(replica(st, RuntimeRole::Web));
    assert_eq!(
        send(&web, &path, token, operation, None).await.status(),
        StatusCode::NOT_FOUND
    );
    let unowned = replica(st, RuntimeRole::Control);
    unowned.readiness.mark_ready();
    let unowned_app = crate::server::build_stateful_router(unowned);
    let rejected = send(&unowned_app, &path, token, operation, None).await;
    assert_eq!(rejected.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(rejected.headers()["retry-after"], "2");
    drop(unowned_app);

    let first = Owner::start(st).await;
    // Only deletion is registered here. Running this against a live owner
    // distinguishes a missing method from a blanket 503 during startup.
    for url in ["/api/team/5", "/api/edit/games/5", "/api/admin/teams/5"] {
        let request = Request::put(url).body(Body::empty()).unwrap();
        let response = first.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
    assert_eq!(
        send(&first.app, &path, None, operation, None)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let denied = first
        .app
        .clone()
        .oneshot(
            Request::get("/api/admin/instances")
                .header("authorization", format!("Bearer {bearer}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let claimed: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "PlayerContainerOperations""#)
        .fetch_one(st.pg())
        .await
        .unwrap();
    assert_eq!(claimed, 0);

    let scope = docker_installation_scope();
    let held = Reservation {
        key: Uuid::new_v4().to_string(),
        slots: 1,
        cpu_millis: 1000,
        memory_bytes: 64 << 20,
    };
    store::reserve(st.pg(), &scope, &CAPACITY, &held)
        .await
        .unwrap();
    let busy = send(&first.app, &path, token, operation, None).await;
    assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(busy.headers()["retry-after"], "5");
    assert!(runtimes(operation).await.is_empty());
    store::release_key(st.pg(), &scope, &held.key)
        .await
        .unwrap();

    // Drop the complete response without consuming the publication. The next
    // control process has a fresh token service, cache, lease and Docker client.
    let lost = send(&first.app, &path, token, operation, None).await;
    assert_eq!(lost.status(), StatusCode::OK);
    drop(lost);
    let before = runtimes(operation).await;
    assert_eq!(before.len(), 1);
    let (publication, backend): (Uuid, String) =
        sqlx::query_as(r#"SELECT id,container_id FROM "Containers""#)
            .fetch_one(st.pg())
            .await
            .unwrap();
    assert_eq!(before[0], backend);
    first.stop().await;

    let second = Owner::start(st).await;
    let replay = send(&second.app, &path, token, operation, None).await;
    assert_eq!(replay.status(), StatusCode::OK);
    let model: ContainerInfoModel =
        serde_json::from_slice(&to_bytes(replay.into_body(), 16384).await.unwrap()).unwrap();
    assert_eq!(model.id, publication.to_string());
    assert_eq!(runtimes(operation).await, before);
    assert_eq!(store::usage(st.pg(), &scope).await.unwrap().2, 1);
    let stale = send(
        &second.app,
        &path,
        token,
        Uuid::new_v4(),
        Some(Uuid::new_v4()),
    )
    .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);
    assert_eq!(runtimes(operation).await, before);

    // Respect the per-instance cooldown and refill the normal request budget.
    tokio::time::sleep(Duration::from_secs(11)).await;
    let destroy = Uuid::new_v4();
    let lost = send(&second.app, &path, token, destroy, Some(publication)).await;
    assert_eq!(lost.status(), StatusCode::OK);
    drop(lost);
    second.stop().await;

    let third = Owner::start(st).await;
    let replay = send(&third.app, &path, token, destroy, Some(publication)).await;
    assert_eq!(replay.status(), StatusCode::OK);
    assert_eq!(
        send(&third.app, &path, token, operation, None)
            .await
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(store::usage(st.pg(), &scope).await.unwrap(), (0, 0, 0));
    assert!(runtimes(operation).await.is_empty());
    third.stop().await;
    Ok(RequestResponse::ok(model))
}
