use crate::app_state::{AppState, SharedState};
use crate::models::internal::configs::AppConfig;
use crate::services::cache::InMemoryCache;
use crate::services::container::{capacity, ContainerManager, DockerContainerManager};
use crate::services::token::TokenService;
use crate::storage::LocalBlobStorage;
use sea_orm::SqlxPostgresConnector;
use std::{process::Command, sync::Arc};
use uuid::Uuid;

pub(crate) struct LiveService(pub(crate) String);

/// Reproduce the finals round boundary while service 900041 is withdrawn.
/// Only this service is scheduled in the synthetic tick. Its peer is a control.
pub(crate) async fn advance_withdrawn_service_round(pool: &sqlx::PgPool, number: i32) -> String {
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(
        r#"
        SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "AdRounds" SET finalized=TRUE WHERE game_id=900001 AND NOT finalized;
    "#,
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let round: i32 = sqlx::query_scalar(
        r#"
        INSERT INTO "AdRounds"(game_id, number, start_time_utc, end_time_utc, finalized)
        VALUES (900001,$1,now(),now()+interval '1 minute',FALSE) RETURNING id"#,
    )
    .bind(number)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let flag = crate::utils::flag_generator::generate_ad_flag().unwrap();
    let inserted = sqlx::query(r#"
        INSERT INTO "AdFlags"(round_id,team_service_id,flag,planted_at,checker_qualified,service_weight)
        SELECT $1,id,$2,now(),TRUE,1.0 FROM "AdTeamServices"
         WHERE id=900041 AND host='' AND port=0"#)
        .bind(round).bind(&flag).execute(&mut *tx).await.unwrap();
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await.unwrap();
    flag
}

impl Drop for LiveService {
    fn drop(&mut self) {
        let _ = Command::new("docker").args(["rm", "-fv", &self.0]).output();
    }
}

pub(crate) fn docker(args: &[&str]) -> String {
    let output = Command::new("docker").args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub(crate) fn assert_file_only_environment(json: &[u8]) {
    let env: Vec<String> = serde_json::from_slice(json).unwrap();
    assert!(!env
        .iter()
        .any(|entry| entry.split('=').next() == Some("RSCTF_FLAG")));
    assert!(env.iter().any(|entry| entry == "RSCTF_FLAG_FILE=/flag"));
}

pub(crate) fn assert_file_only_flag(container: &str, expected: &str) {
    let env = docker(&["inspect", "--format", "{{json .Config.Env}}", container]);
    assert_file_only_environment(env.as_bytes());
    assert!(docker(&["exec", container, "cat", "/flag"]) == expected);
}

pub(crate) fn service_network_endpoint(container: &str) -> serde_json::Value {
    let networks: serde_json::Value = serde_json::from_str(&docker(&[
        "inspect",
        "--format",
        "{{json .NetworkSettings.Networks}}",
        container,
    ]))
    .unwrap();
    networks[crate::services::ad_vpn::services_network()].clone()
}

pub(crate) fn docker_state(pool: &sqlx::PgPool) -> SharedState {
    let manager = capacity::CapacityGatedDockerManager::from_env(
        DockerContainerManager::connect().unwrap(),
        pool.clone(),
    )
    .unwrap();
    runtime_state(pool, Arc::new(manager))
}

pub(crate) fn runtime_state(
    pool: &sqlx::PgPool,
    manager: Arc<dyn ContainerManager>,
) -> SharedState {
    AppState::new(
        SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone()),
        Arc::new(AppConfig::default()),
        Arc::new(InMemoryCache::new()),
        Arc::new(LocalBlobStorage::new(
            std::env::temp_dir().join(format!("rsctf-reset-{}", Uuid::new_v4())),
        )),
        // The live flows span several image replacements.
        TokenService::new("0123456789abcdef0123456789abcdef", 15 * 60),
        manager,
    )
}
