use super::*;
use crate::services::container::{
    docker_installation_scope, IMAGE_REFERENCE_LABEL, IMAGE_SCOPE_LABEL,
};
use bollard::models::{ContainerConfig, ImageInspect};

mod postgres;

pub(crate) async fn set_on_demand(pool: &sqlx::PgPool, enabled: bool) {
    sqlx::query(
        r#"INSERT INTO "Configs" (config_key, value) VALUES ($1, $2)
           ON CONFLICT (config_key) DO UPDATE SET value = EXCLUDED.value"#,
    )
    .bind(crate::services::container_policy::BUILD_IMAGES_ON_DEMAND_KEY)
    .bind(enabled.to_string())
    .execute(pool)
    .await
    .unwrap();
}

/// Use the same scanner and queue as the maintenance owner without a live
/// timer in the disposable player-start fixture.
pub(crate) async fn reconcile_once(st: &SharedState) {
    let mut cursor = 0;
    queue::scan(st, &mut cursor).await.unwrap();
    queue::consume(st).await.unwrap();
}

pub(crate) async fn refresh_base(docker: &Docker, base: &str, destination: &str) {
    let recipe = format!("FROM {base}\nLABEL test.updated={}\n", Uuid::new_v4());
    let archive = archive_tests::zip_entries(
        &[("Dockerfile", recipe.as_bytes())],
        zip::CompressionMethod::Stored,
    );
    let built = build_from_context(docker, destination, archive, Some(".")).await;
    assert_eq!(built.status, ChallengeBuildStatus::Success);
}

#[test]
fn retrying_repair_history_cannot_queue_over_a_successful_runtime() {
    use ChallengeBuildStatus::{Failed, Success};
    assert_eq!(
        audit_retry_trigger("RuntimeRepair", Success),
        "RuntimeRepair"
    );
    assert_eq!(audit_retry_trigger("RuntimeRepair", Failed), "AutoRetry");
    assert_eq!(audit_retry_trigger("Manual", Success), "AutoRetry");
}

#[test]
fn retries_double_and_saturate_even_for_extreme_attempt_counts() {
    assert_eq!(
        [1, 2, 3, 4, 5, 6, 7, 8, i32::MAX].map(backoff_seconds),
        [30, 60, 120, 240, 480, 960, 1800, 1800, 1800]
    );
}

#[test]
fn repair_errors_never_echo_docker_output_into_the_queue_or_history() {
    assert_eq!(
        failure_reason("failed to set up container networking: docker0 private id"),
        "Docker network unavailable. Check the bridge and registry connectivity."
    );
    assert_eq!(
        failure_reason("unauthorized: registry.example/private/challenge"),
        "Registry access denied."
    );
    assert_eq!(
        failure_reason("no space left on device: /private/build/contents"),
        "Build host resources exhausted. Check available disk and memory."
    );
    assert_eq!(
        failure_reason("custom build output: private details"),
        "Runtime image build or verification failed."
    );
}

#[test]
fn only_managed_images_missing_both_labels_are_legacy() {
    let reference = "docker.io/rsctf/1/challenge:latest";
    let image = |labels| ImageInspect {
        config: Some(ContainerConfig {
            labels: Some(labels),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut labels = std::collections::HashMap::new();
    labels.insert("other".to_string(), "unrelated".to_string());
    assert!(!legacy_image(&image(labels.clone()), None).unwrap());
    assert!(legacy_image(&image(labels.clone()), Some(reference)).unwrap());
    labels.insert(IMAGE_REFERENCE_LABEL.into(), reference.into());
    assert!(legacy_image(&image(labels.clone()), Some(reference)).is_err());
    labels.insert(IMAGE_SCOPE_LABEL.into(), docker_installation_scope());
    assert!(!legacy_image(&image(labels.clone()), Some(reference)).unwrap());
    labels.insert(
        IMAGE_SCOPE_LABEL.into(),
        format!("other-{}", docker_installation_scope()),
    );
    assert!(legacy_image(&image(labels), Some(reference)).is_err());
}
