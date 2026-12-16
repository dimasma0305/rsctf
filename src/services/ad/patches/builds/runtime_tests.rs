//! Real namespace/cgroup tests; assertions cannot be replaced by a mock runner.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

#[tokio::test]
#[ignore = "requires a small local Docker image with a repository digest"]
async fn native_starter_export_verifies_the_config_not_the_manifest() {
    let docker = base::local_docker().unwrap();
    let digest = std::env::var("RSCTF_NATIVE_PATCH_TEST_DIGEST").unwrap();
    assert!(crate::services::challenge_images::is_repository_digest(
        &digest
    ));
    let approved = base::ApprovedBase::new(digest.clone(), None, false).unwrap();
    let budget = oci::Budget {
        archive: 512 * limits::MIB,
        expanded: 1024 * limits::MIB,
        oversized: Failure::BaseTooLarge,
    };
    let id = approved.resolve(&docker, budget.expanded).await.unwrap();
    assert_eq!(
        approved.resolve(&docker, 1).await,
        Err(Failure::BaseTooLarge)
    );
    let saved = runner::bounded(
        docker.export_image(&id),
        &std::env::temp_dir(),
        budget.archive,
        Failure::BaseTooLarge,
    )
    .await
    .unwrap();
    let image = archive::base_layout(saved, &id, budget).unwrap();
    assert!(id == image.config || id == image.manifest || id == digest.split_once('@').unwrap().1);
    assert_eq!(approved.reference, digest);
    let missing = base::ApprovedBase::new(
        format!("missing.invalid/starter@sha256:{}", "f".repeat(64)),
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        missing.resolve(&docker, budget.expanded).await,
        Err(Failure::Base)
    );
}

#[tokio::test]
#[ignore = "requires Docker and the pinned native builder image"]
async fn native_builder_reads_private_tmpfs_output() {
    use bollard::container::{Config, LogsOptions, RemoveContainerOptions};
    use bollard::models::HostConfig;
    use futures::StreamExt;
    // A fixed text fixture exercises retrieval only; it never builds uploaded
    // code or bypasses the production builder's cgroup preflight.
    let docker = bollard::Docker::connect_with_local_defaults().unwrap();
    let limits = limits::Limits::default();
    let image = runner::configuration(
        false,
        uuid::Uuid::new_v4(),
        limits,
        limits.resources(0, 0, 0).unwrap(),
    )
    .image;
    let created = docker
        .create_container(
            None::<bollard::container::CreateContainerOptions<String>>,
            Config {
                image,
                user: Some("1000:1000".to_string()),
                entrypoint: Some(vec![
                    "sh".into(),
                    "-ceu".into(),
                    "printf fixture > /work/result.oci; echo READY; sleep 60".into(),
                ]),
                host_config: Some(HostConfig {
                    network_mode: Some("none".into()),
                    readonly_rootfs: Some(true),
                    cap_drop: Some(vec!["ALL".into()]),
                    tmpfs: Some(std::collections::HashMap::from([(
                        "/work".into(),
                        "rw,nosuid,nodev,size=1m,uid=1000,gid=1000,mode=0700".into(),
                    )])),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        docker
            .start_container::<String>(&created.id, None)
            .await
            .map_err(|_| Failure::Unavailable)?;
        let mut logs = docker.logs(
            &created.id,
            Some(LogsOptions::<String> {
                follow: true,
                stdout: true,
                ..Default::default()
            }),
        );
        logs.next()
            .await
            .ok_or(Failure::Unavailable)?
            .map_err(|_| Failure::Unavailable)?;
        runner::read_output(
            &docker,
            &created.id,
            &std::env::temp_dir(),
            limits::MAX_ARCHIVE_BYTES,
        )
        .await
    })
    .await;
    docker
        .remove_container(
            &created.id,
            Some(RemoveContainerOptions {
                force: true,
                v: true,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    assert_eq!(result.unwrap().unwrap().bytes(), b"fixture");
}

#[tokio::test]
#[ignore = "requires cgroup-enforced Docker, scoped AppArmor, the native probe image and 3 GiB work budget"]
async fn rootless_builder_security_boundaries() {
    assert_eq!(
        limits::Limits::from_env().unwrap().work_storage_mib,
        3072,
        "use the CI fixture's explicit RSCTF_AD_PATCH_BUILD_LIMITS"
    );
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
        base: base::ApprovedBase::new(base.clone(), None, false).unwrap(),
        configured_recipe: None,
        recipe: format!("FROM rsctf-starter\nRUN [\"/probe\",\"{action}\"]\n").into_bytes(),
    };
    let attempt = uuid::Uuid::new_v4();
    let candidate = tokio::time::timeout(
        DEADLINE,
        runner::build(attempt, context("scratch"), &std::env::temp_dir()),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(candidate.elapsed_ms > 0);
    assert_eq!(candidate.base, base);
    eprintln!("native rootless build: {} ms", candidate.elapsed_ms);
    if let Ok(path) = std::env::var("RSCTF_NATIVE_PATCH_TEST_OUTPUT") {
        use std::os::unix::fs::OpenOptionsExt;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        std::io::copy(&mut candidate.image.archive.reader().unwrap(), &mut output).unwrap();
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
    // The same real sandbox must stop a temporary write beyond its configured
    // work budget, even though the successful candidate contains no scratch file.
    assert!(matches!(
        tokio::time::timeout(
            DEADLINE,
            runner::build(
                uuid::Uuid::new_v4(),
                context("scratch-exhausted"),
                &std::env::temp_dir()
            ),
        )
        .await
        .unwrap(),
        Err(Failure::StorageLimit)
    ));
    for action in [
        "host",
        "network",
        "network-datagram",
        "network6-datagram",
        "privileged",
    ] {
        let result = tokio::time::timeout(
            DEADLINE,
            runner::build(uuid::Uuid::new_v4(), context(action), &std::env::temp_dir()),
        )
        .await
        .unwrap();
        assert!(
            matches!(result, Err(Failure::Build)),
            "{action} did not fail at the isolated build boundary"
        );
    }
    let mut wrong = context("normal");
    wrong.base =
        base::ApprovedBase::new(format!("sha256:{}", "f".repeat(64)), None, false).unwrap();
    assert!(matches!(
        runner::build(uuid::Uuid::new_v4(), wrong, &std::env::temp_dir()).await,
        Err(Failure::Base)
    ));
    // Removing this test's generated tag cannot affect any unrelated image name.
    let tag = format!(
        "rsctf-patch/{}:{attempt}",
        crate::services::container::docker_installation_scope()
    );
    docker.remove_image(&tag, None, None).await.unwrap();
}
