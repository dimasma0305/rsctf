//! Real namespace/cgroup tests; assertions cannot be replaced by a mock runner.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

#[tokio::test]
#[ignore = "requires cgroup-enforced Docker, scoped AppArmor, and RSCTF_NATIVE_PATCH_TEST_BASE"]
async fn rootless_builder_security_boundaries() {
    let base = std::env::var("RSCTF_NATIVE_PATCH_TEST_BASE").unwrap();
    let mut source = tar::Builder::new(Vec::new());
    // This supplied recipe must never be selected by the Dockerfile frontend.
    archive::append(
        &mut source,
        "Dockerfile",
        b"FROM definitely-not-approved\nRUN false\n",
        0o644,
    )
    .unwrap();
    source.finish().unwrap();
    let source = source.into_inner().unwrap();
    let context = |action: &str| archive::Context {
        source: source.clone(),
        base: base.clone(),
        configured_recipe: None,
        recipe: format!("FROM rsctf-starter\nRUN [\"/probe\",\"{action}\"]\n").into_bytes(),
    };
    let attempt = uuid::Uuid::new_v4();
    let candidate = tokio::time::timeout(DEADLINE, runner::build(attempt, context("normal")))
        .await
        .unwrap()
        .unwrap();
    assert!(candidate.elapsed_ms > 0);
    eprintln!("native rootless build: {} ms", candidate.elapsed_ms);
    if let Ok(path) = std::env::var("RSCTF_NATIVE_PATCH_TEST_OUTPUT") {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        output.write_all(&candidate.image.bytes).unwrap();
    }
    let docker = bollard::Docker::connect_with_local_defaults().unwrap();
    assert_eq!(
        docker
            .inspect_image(&candidate.image.config)
            .await
            .unwrap()
            .id
            .as_deref(),
        Some(candidate.image.config.as_str())
    );
    for action in [
        "host",
        "network",
        "network-datagram",
        "network6-datagram",
        "privileged",
    ] {
        let result = tokio::time::timeout(
            DEADLINE,
            runner::build(uuid::Uuid::new_v4(), context(action)),
        )
        .await
        .unwrap();
        assert!(
            matches!(result, Err(Failure::Build)),
            "{action} did not fail at the isolated build boundary"
        );
    }
    let mut wrong = context("normal");
    wrong.base = format!("sha256:{}", "f".repeat(64));
    assert!(matches!(
        runner::build(uuid::Uuid::new_v4(), wrong).await,
        Err(Failure::Base)
    ));
    // Removing this test's generated tag cannot affect any unrelated image name.
    let tag = format!(
        "rsctf-patch/{}:{attempt}",
        crate::services::container::docker_installation_scope()
    );
    docker.remove_image(&tag, None, None).await.unwrap();
}
