use super::{
    archive::{self, Context, Image},
    limits::{Limits, Resources, MIB},
    oci::Budget,
    spool::{self, Spool},
    Failure,
};
use bollard::{
    container::{
        Config, CreateContainerOptions, ListContainersOptions, LogOutput, LogsOptions,
        RemoveContainerOptions, StartContainerOptions,
    },
    exec::{CreateExecOptions, StartExecResults},
    image::{CreateImageOptions, ImportImageOptions, ListImagesOptions, RemoveImageOptions},
    models::{ContainerState, HostConfig, HostConfigLogConfig},
    Docker,
};
use futures::StreamExt;
use std::{collections::HashMap, path::Path, time::Instant};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

const BUILDER: &str =
    "moby/buildkit@sha256:504731e577c20559c00f968f33219f30115e70be29ab96728d1d06e963fc494b";
const LABEL: &str = "org.rsctf.patch-build";
fn repository() -> String {
    format!(
        "rsctf-patch/{}",
        crate::services::container::docker_installation_scope()
    )
}
// PID 1 imposes a wall-clock deadline even if RSCTF crashes or loses its lease.
const BOOTSTRAP: &str = "mkdir -p /work/home /work/tmp /work/run /work/input; while [ ! -f /work/ready ]; do sleep 1; done; exec rootlesskit --net=none --copy-up=/etc --disable-host-loopback sh /work/input/rsctf-build.sh";

pub(super) struct Candidate {
    pub local_id: String,
    pub image: Image,
    pub daemon: String,
    pub base: String,
    pub recipe: Option<String>,
    pub elapsed_ms: i64,
}

struct Capsule {
    docker: Docker,
    id: String,
}
impl Capsule {
    async fn transfer_failure(&self, fallback: Failure) -> Failure {
        let state = self
            .docker
            .inspect_container(&self.id, None)
            .await
            .ok()
            .and_then(|container| container.state);
        classify_transfer_failure(state, fallback)
    }

    async fn remove(&self) -> Result<(), Failure> {
        self.docker
            .remove_container(
                &self.id,
                Some(RemoveContainerOptions {
                    force: true,
                    v: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|_| Failure::Storage)
    }
}

// Both transfers require a running builder. An interrupted Docker exec can
// otherwise look like a local storage error or a malformed output archive.
fn classify_transfer_failure(state: Option<ContainerState>, fallback: Failure) -> Failure {
    match state {
        Some(state) if state.oom_killed == Some(true) => Failure::MemoryLimit,
        Some(state) if state.running == Some(true) => fallback,
        _ => Failure::Unavailable,
    }
}

#[test]
fn interrupted_builder_is_distinct_from_storage_and_memory_failures() {
    let mut state = ContainerState {
        running: Some(true),
        ..Default::default()
    };
    for failure in [Failure::Storage, Failure::Image, Failure::OutputTooLarge] {
        assert_eq!(
            classify_transfer_failure(Some(state.clone()), failure),
            failure
        );
    }
    state.running = Some(false);
    assert_eq!(
        classify_transfer_failure(Some(state.clone()), Failure::Storage),
        Failure::Unavailable
    );
    assert_eq!(
        classify_transfer_failure(None, Failure::Image),
        Failure::Unavailable
    );
    state.oom_killed = Some(true);
    assert_eq!(
        classify_transfer_failure(Some(state), Failure::Storage),
        Failure::MemoryLimit
    );
}
impl Drop for Capsule {
    fn drop(&mut self) {
        let docker = self.docker.clone();
        let id = self.id.clone();
        tokio::spawn(async move {
            let _ = docker
                .remove_container(
                    &id,
                    Some(RemoveContainerOptions {
                        force: true,
                        v: true,
                        ..Default::default()
                    }),
                )
                .await;
        });
    }
}

pub(super) fn configuration(
    apparmor: bool,
    attempt: Uuid,
    limits: Limits,
    resources: Resources,
) -> Config<String> {
    // keyctl stays blocked with ENOSYS so runc can use its keyring-less path;
    // add_key/request_key remain denied. No keyring API is granted to uploads.
    let mut security = vec![format!("seccomp={}", include_str!("seccomp.json"))];
    if apparmor {
        security.push("apparmor=rsctf-patch-builder".into());
    }
    Config {
        image: Some(BUILDER.into()),
        user: Some("1000:1000".into()),
        entrypoint: Some(vec![
            "timeout".into(),
            "-s".into(),
            "KILL".into(),
            "300".into(),
            "sh".into(),
            "-eu".into(),
            "-c".into(),
            BOOTSTRAP.into(),
        ]),
        env: Some(vec![
            "HOME=/work/home".into(),
            "TMPDIR=/work/tmp".into(),
            "XDG_RUNTIME_DIR=/work/run".into(),
            format!("RSCTF_SNAPSHOTTER={}", limits.snapshotter.name()),
            format!("RSCTF_OUTPUT_BYTES={}", limits.output_archive_mib * MIB),
        ]),
        labels: Some(HashMap::from([
            (LABEL.into(), attempt.to_string()),
            (
                "org.rsctf.installation".into(),
                crate::services::container::docker_installation_scope(),
            ),
        ])),
        host_config: Some(HostConfig {
            network_mode: Some("none".into()),
            readonly_rootfs: Some(true),
            privileged: Some(false),
            cap_drop: Some(vec!["ALL".into()]),
            cap_add: Some(vec!["SETUID".into(), "SETGID".into()]),
            memory: Some(resources.memory as i64),
            memory_swap: Some(resources.memory as i64),
            nano_cpus: Some(2_000_000_000),
            pids_limit: Some(512),
            security_opt: Some(security),
            masked_paths: Some(vec![]),
            readonly_paths: Some(vec![]),
            tmpfs: Some(HashMap::from([
                (
                    "/work".into(),
                    // Docker otherwise adds noexec: build snapshots must run
                    // the approved toolchain inside this private tmpfs.
                    format!(
                        "rw,exec,nosuid,nodev,size={},uid=1000,gid=1000,mode=0700",
                        resources.work
                    ),
                ),
                ("/tmp".into(), "rw,nosuid,nodev,size=32m,mode=1777".into()),
                (
                    "/run".into(),
                    "rw,nosuid,nodev,size=16m,uid=1000,gid=1000".into(),
                ),
                (
                    "/home/user/.local/share/buildkit".into(),
                    "rw,nosuid,nodev,size=1m,uid=1000,gid=1000".into(),
                ),
            ])),
            log_config: Some(HostConfigLogConfig {
                typ: Some("local".into()),
                config: Some(HashMap::from([
                    ("max-size".into(), "64k".into()),
                    ("max-file".into(), "1".into()),
                    ("compress".into(), "false".into()),
                ])),
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Called while holding the installation's coordinator lease. Never touch an
/// unlabeled container, another installation, or a live container younger than
/// the independent watchdog. This also reaps inputs after a process crash.
pub(super) async fn reap(db: &mut sqlx::PgConnection) -> Result<bool, Failure> {
    let docker = super::base::local_docker()?;
    let filters = HashMap::from([(
        "label".to_string(),
        vec![
            LABEL.to_string(),
            format!(
                "org.rsctf.installation={}",
                crate::services::container::docker_installation_scope()
            ),
        ],
    )]);
    let containers = docker
        .list_containers(Some(ListContainersOptions {
            all: true,
            filters,
            ..Default::default()
        }))
        .await
        .map_err(|_| Failure::Unavailable)?;
    for container in containers {
        if container.state.as_deref() != Some("running")
            || container
                .created
                .is_some_and(|time| chrono::Utc::now().timestamp() - time > 330)
        {
            if let Some(id) = container.id {
                docker
                    .remove_container(
                        &id,
                        Some(RemoveContainerOptions {
                            force: true,
                            v: true,
                            ..Default::default()
                        }),
                    )
                    .await
                    .map_err(|_| Failure::Storage)?;
            }
        } else {
            // A predecessor may have lost its DB session while its build still
            // runs. Do not overlap its resource budget with another build.
            return Ok(false);
        }
    }
    let repo = repository();
    let filters = HashMap::from([("reference".to_string(), vec![format!("{repo}:*")])]);
    let images = docker
        .list_images(Some(ListImagesOptions {
            filters,
            ..Default::default()
        }))
        .await
        .map_err(|_| Failure::Unavailable)?;
    let ids: Vec<String> = images.iter().map(|image| image.id.clone()).collect();
    let retained: Vec<String> = sqlx::query_scalar(
        r#"SELECT image_id FROM "AdProtectedLocalImages" WHERE image_id=ANY($1)"#,
    )
    .bind(&ids)
    .fetch_all(&mut *db)
    .await
    .map_err(|_| Failure::Storage)?;
    let retained: std::collections::HashSet<_> = retained.into_iter().collect();
    // Retained images do not consume the cleanup batch, otherwise a busy
    // installation could starve all older garbage indefinitely.
    for image in images
        .into_iter()
        .filter(|image| !retained.contains(&image.id))
        .take(100)
    {
        for tag in image
            .repo_tags
            .iter()
            .filter(|tag| tag.starts_with(&format!("{repo}:")))
        {
            // Remove only our attempt tag; never force removal of another tag
            // or an image still used by a container.
            match docker
                .remove_image(
                    tag,
                    Some(RemoveImageOptions {
                        force: false,
                        noprune: true,
                    }),
                    None,
                )
                .await
            {
                Ok(_)
                | Err(bollard::errors::Error::DockerResponseServerError {
                    status_code: 404 | 409,
                    ..
                }) => {}
                Err(_) => return Err(Failure::Storage),
            }
        }
    }
    Ok(true)
}

async fn send_inputs(docker: &Docker, id: &str, archive: Spool) -> Result<(), Failure> {
    let exec = docker
        .create_exec(
            id,
            CreateExecOptions {
                attach_stdin: Some(true),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                user: Some("1000:1000"),
                cmd: Some(vec![
                    "sh",
                    "-eu",
                    "-c",
                    "mkdir -p /work/input; tar -xf - -C /work/input; touch /work/ready",
                ]),
                ..Default::default()
            },
        )
        .await
        .map_err(|_| Failure::Storage)?;
    let StartExecResults::Attached {
        mut input,
        mut output,
    } = docker
        .start_exec(&exec.id, None)
        .await
        .map_err(|_| Failure::Storage)?
    else {
        return Err(Failure::Storage);
    };
    let mut source = tokio::fs::File::from_std(archive.reader().map_err(|_| Failure::Storage)?);
    tokio::io::copy(&mut source, &mut input)
        .await
        .map_err(|_| Failure::Storage)?;
    input.shutdown().await.map_err(|_| Failure::Storage)?;
    while let Some(result) = output.next().await {
        result.map_err(|_| Failure::Storage)?;
    }
    if docker
        .inspect_exec(&exec.id)
        .await
        .map_err(|_| Failure::Storage)?
        .exit_code
        != Some(0)
    {
        return Err(Failure::Storage);
    }
    Ok(())
}

pub(super) async fn bounded<S, E>(
    mut stream: S,
    directory: &Path,
    limit: u64,
    oversized: Failure,
) -> Result<Spool, Failure>
where
    S: futures::Stream<Item = Result<bytes::Bytes, E>> + Unpin,
{
    let directory = directory.to_owned();
    let mut result = tokio::task::spawn_blocking(move || Spool::new_in(&directory, limit))
        .await
        .map_err(|_| Failure::Storage)??;
    let mut output =
        tokio::fs::File::from_std(result.file.try_clone().map_err(|_| Failure::Storage)?);
    while let Some(block) = stream.next().await {
        let block = block.map_err(|_| Failure::Image)?;
        if block.len() as u64 > limit.saturating_sub(result.len) {
            return Err(oversized);
        }
        output
            .write_all(&block)
            .await
            .map_err(|e| spool::failure(e, oversized))?;
        result.len += block.len() as u64;
    }
    output
        .flush()
        .await
        .map_err(|e| spool::failure(e, oversized))?;
    Ok(result)
}

fn unavailable(_error: impl std::fmt::Debug) -> Failure {
    // Only the fixed-fixture test binary exposes bootstrap diagnostics. Player
    // requests and production logs retain the public failure classification.
    #[cfg(test)]
    eprintln!("rootless builder bootstrap: {_error:?}");
    Failure::Unavailable
}

fn image_failure(_stage: &str, _error: impl std::fmt::Debug) -> Failure {
    #[cfg(test)]
    eprintln!("rootless fixture image {_stage}: {_error:?}");
    Failure::Image
}

/// Docker's archive endpoint cannot see container tmpfs contents. Read through
/// the container's mount namespace as its unprivileged user, with a fixed path.
pub(super) async fn read_output(
    docker: &Docker,
    id: &str,
    directory: &Path,
    limit: u64,
) -> Result<Spool, Failure> {
    let exec = docker
        .create_exec(
            id,
            CreateExecOptions {
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                user: Some("1000:1000"),
                cmd: Some(vec!["/bin/cat", "/work/result.oci"]),
                ..Default::default()
            },
        )
        .await
        .map_err(|error| image_failure("create output reader", error))?;
    let StartExecResults::Attached { output, .. } = docker
        .start_exec(&exec.id, None)
        .await
        .map_err(|error| image_failure("start output reader", error))?
    else {
        return Err(Failure::Image);
    };
    let bytes = bounded(
        output.map(|result| match result {
            Ok(LogOutput::StdOut { message }) => Ok(message),
            Ok(_) => Err(Failure::Image),
            Err(error) => Err(image_failure("output stream", error)),
        }),
        directory,
        limit,
        Failure::OutputTooLarge,
    )
    .await?;
    if docker
        .inspect_exec(&exec.id)
        .await
        .map_err(|error| image_failure("output reader status", error))?
        .exit_code
        != Some(0)
    {
        return Err(Failure::Image);
    }
    Ok(bytes)
}

/// Organizer preflight. Use the actual confined build and import path without
/// touching a game, reading player source or running the resulting service.
pub async fn check_builder(reference: String) -> anyhow::Result<()> {
    let base = super::base::ApprovedBase::new(reference, None, false).map_err(|_| {
        anyhow::anyhow!("Use a local sha256 ID or an image pinned by repository digest")
    })?;
    let attempt = Uuid::new_v4();
    let mut source = tar::Builder::new(Vec::new());
    archive::append(&mut source, "probe", attempt.as_bytes(), 0o600)
        .map_err(|_| anyhow::anyhow!("Cannot prepare the build check"))?;
    let context = Context {
        source: source.into_inner()?,
        recipe: b"FROM rsctf-starter\nCOPY probe /.rsctf-build-check\n".to_vec(),
        configured_recipe: None,
        base,
    };
    let docker = super::base::local_docker()
        .map_err(|_| anyhow::anyhow!("Use a local Docker socket on the build host"))?;
    let directory = std::env::temp_dir().join(format!("rsctf-check-{attempt}"));
    tokio::fs::create_dir(&directory).await?;
    let result = tokio::time::timeout(super::DEADLINE, build(attempt, context, &directory))
        .await
        .unwrap_or(Err(Failure::Timeout))
        .map(drop);
    let _ = tokio::fs::remove_dir(directory.join("patch-builds")).await;
    let _ = tokio::fs::remove_dir(directory).await;
    let cleanup = docker
        .remove_image(
            &format!("{}:{attempt}", repository()),
            Some(RemoveImageOptions {
                force: false,
                noprune: true,
            }),
            None,
        )
        .await;
    result.map_err(|failure| {
        let hint = match failure {
            Failure::Base | Failure::Image => "Check the local starter digest, image format and layers",
            Failure::Unavailable => "Check Docker access, cgroup limits, the builder image, AppArmor and nested user mappings",
            _ => "Check the patch build limits and available storage",
        };
        anyhow::anyhow!("{}: {hint}", failure.code())
    })?;
    cleanup?;
    Ok(())
}

pub(super) async fn build(
    attempt: Uuid,
    context: Context,
    storage: &Path,
) -> Result<Candidate, Failure> {
    let started = Instant::now();
    let limits = Limits::from_env()?;
    let directory = storage.join("patch-builds");
    let prepare = directory.clone();
    tokio::task::spawn_blocking(move || {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&prepare)
            .map_err(|_| Failure::Storage)
    })
    .await
    .map_err(|_| Failure::Storage)??;
    let base_budget = Budget {
        archive: limits.base_archive_mib * MIB,
        expanded: limits.expanded_layers_mib * MIB,
        oversized: Failure::BaseTooLarge,
    };
    let output_budget = Budget {
        archive: limits.output_archive_mib * MIB,
        expanded: limits.expanded_layers_mib * MIB,
        oversized: Failure::OutputTooLarge,
    };
    let docker = super::base::local_docker()?;
    let info = docker.info().await.map_err(unavailable)?;
    if info.memory_limit != Some(true)
        || info.swap_limit != Some(true)
        || info.cpu_cfs_quota != Some(true)
        || info.pids_limit != Some(true)
        || info
            .warnings
            .as_ref()
            .is_some_and(|items| items.iter().any(|s| s.contains("without cgroups")))
    {
        return Err(unavailable(
            "Docker cannot enforce the required cgroup limits",
        ));
    }
    let daemon = info
        .id
        .filter(|id| !id.trim().is_empty())
        .ok_or(Failure::Unavailable)?;
    let apparmor = info
        .security_options
        .as_ref()
        .is_some_and(|options| options.iter().any(|s| s == "name=apparmor"));
    let local_id = context.base.resolve(&docker, base_budget.expanded).await?;
    if docker.inspect_image(BUILDER).await.is_err() {
        let mut pull = docker.create_image(
            Some(CreateImageOptions {
                from_image: BUILDER,
                ..Default::default()
            }),
            None,
            None,
        );
        while let Some(result) = pull.next().await {
            result.map_err(unavailable)?;
        }
    }
    tracing::info!(%attempt, stage = "export_base", "ZIP patch build progress");
    let saved = bounded(
        docker.export_image(&local_id),
        &directory,
        base_budget.archive,
        Failure::BaseTooLarge,
    )
    .await?;
    let bundle = tokio::task::spawn_blocking(move || {
        let base = archive::base_layout(saved, &local_id, base_budget)?;
        let resources =
            limits.resources(base.archive.len, base.expanded, context.source.len() as u64)?;
        let bundle_limit = base.archive.len + context.source.len() as u64 + 1024 * 1024;
        let mut bundle = tar::Builder::new(base.archive.sibling(bundle_limit)?);
        archive::append(&mut bundle, "source.tar", &context.source, 0o600)?;
        let mut header = tar::Header::new_gnu();
        header.set_size(base.archive.len);
        header.set_mode(0o600);
        header.set_cksum();
        bundle
            .append_data(
                &mut header,
                "base.tar",
                base.archive.slice(0, base.archive.len),
            )
            .map_err(|e| spool::failure(e, Failure::StorageLimit))?;
        archive::append(&mut bundle, "Dockerfile", &context.recipe, 0o600)?;
        archive::append(&mut bundle, "base-digest", base.manifest.as_bytes(), 0o600)?;
        // The fixed-fixture test binary retains diagnostics; production never
        // forwards compiler output into the marker stream or player responses.
        let script = include_str!("build.sh");
        #[cfg(test)]
        let script = script.replace(">/dev/null 2>&1", "2>&1");
        archive::append(&mut bundle, "rsctf-build.sh", script.as_bytes(), 0o700)?;
        bundle
            .finish()
            .map_err(|e| spool::failure(e, Failure::StorageLimit))?;
        Ok::<_, Failure>((
            bundle
                .into_inner()
                .map_err(|e| spool::failure(e, Failure::StorageLimit))?,
            context.base.reference,
            context.configured_recipe,
            resources,
        ))
    })
    .await
    .map_err(|_| Failure::Source)??;
    if info
        .mem_total
        .is_none_or(|n| n < (bundle.3.memory + 512 * MIB) as i64)
    {
        return Err(Failure::Capacity);
    }
    tracing::info!(
        %attempt,
        work_bytes = bundle.3.work,
        memory_bytes = bundle.3.memory,
        "ZIP patch build resource limits"
    );
    let created = docker
        .create_container(
            Some(CreateContainerOptions {
                name: format!("rsctf-patch-{attempt}"),
                platform: None,
            }),
            configuration(apparmor, attempt, limits, bundle.3),
        )
        .await
        .map_err(unavailable)?;
    let capsule = Capsule {
        docker: docker.clone(),
        id: created.id,
    };
    docker
        .start_container(&capsule.id, None::<StartContainerOptions<String>>)
        .await
        .map_err(unavailable)?;
    if let Err(error) = send_inputs(&docker, &capsule.id, bundle.0).await {
        return Err(capsule.transfer_failure(error).await);
    }
    let mut logs = docker.logs(
        &capsule.id,
        Some(LogsOptions::<String> {
            follow: true,
            stdout: true,
            stderr: true,
            ..Default::default()
        }),
    );
    let mut ready = false;
    let mut seen = Vec::new();
    while let Some(line) = logs.next().await {
        let line = line.map_err(|_| Failure::Build)?.into_bytes();
        if seen.len() + line.len() > 65536 {
            return Err(Failure::Build);
        }
        seen.extend_from_slice(&line);
        if seen
            .windows(b"RSCTF_PATCH_READY\n".len())
            .any(|part| part == b"RSCTF_PATCH_READY\n")
        {
            ready = true;
            break;
        }
    }
    if !ready {
        super::diagnostics::record(attempt, &seen);
        let state = docker
            .inspect_container(&capsule.id, None)
            .await
            .ok()
            .and_then(|c| c.state);
        if state.as_ref().is_some_and(|s| s.oom_killed == Some(true)) {
            return Err(Failure::MemoryLimit);
        }
        if state.is_none_or(|s| matches!(s.exit_code, Some(137 | 143))) {
            return Err(Failure::Unavailable);
        }
        if seen
            .windows(b"RSCTF_PATCH_STORAGE_LIMIT".len())
            .any(|p| p == b"RSCTF_PATCH_STORAGE_LIMIT")
        {
            return Err(Failure::StorageLimit);
        }
        if seen
            .windows(b"RSCTF_PATCH_OUTPUT_LIMIT".len())
            .any(|p| p == b"RSCTF_PATCH_OUTPUT_LIMIT")
        {
            return Err(Failure::OutputTooLarge);
        }
        #[cfg(test)]
        eprintln!(
            "rootless fixture bootstrap output: {}",
            String::from_utf8_lossy(&seen)
        );
        return Err(
            if seen
                .windows(b"RSCTF_PATCH_BUILDING\n".len())
                .any(|part| part == b"RSCTF_PATCH_BUILDING\n")
            {
                Failure::Build
            } else {
                Failure::Unavailable
            },
        );
    }
    tracing::info!(%attempt, stage = "retrieve_output", "ZIP patch build progress");
    let output = match read_output(&docker, &capsule.id, &directory, output_budget.archive).await {
        Ok(output) => output,
        Err(error) => return Err(capsule.transfer_failure(error).await),
    };
    capsule.remove().await?;
    tracing::info!(%attempt, stage = "verify_output", "ZIP patch build progress");
    let image = tokio::task::spawn_blocking(move || archive::verify(output, output_budget))
        .await
        .map_err(|_| Failure::Image)??;
    // Loading is separate from compilation and never changes a running service.
    // Only an independently verified archive reaches the production daemon.
    let tag = format!("{}:{attempt}", repository());
    tracing::info!(%attempt, stage = "prepare_import", "ZIP patch build progress");
    let (image, import, tag) = tokio::task::spawn_blocking(move || {
        archive::for_import(&image, &tag, output_budget).map(|bytes| (image, bytes, tag))
    })
    .await
    .map_err(|_| Failure::Image)??;
    let file = tokio::fs::File::from_std(import.reader().map_err(|_| Failure::Storage)?);
    let io_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let failed = io_failed.clone();
    tracing::info!(%attempt, stage = "import_image", "ZIP patch build progress");
    let stream =
        tokio_util::io::ReaderStream::with_capacity(file, 65536).map(move |block| match block {
            Ok(bytes) => bytes,
            Err(_) => {
                failed.store(true, std::sync::atomic::Ordering::Relaxed);
                bytes::Bytes::new()
            }
        });
    let mut load = docker.import_image_stream(ImportImageOptions { quiet: true }, stream, None);
    while let Some(result) = load.next().await {
        let progress = result.map_err(|error| image_failure("load stream", error))?;
        if let Some(error) = progress.error {
            return Err(image_failure("load response", error));
        }
    }
    if io_failed.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(Failure::Storage);
    }
    let loaded = docker
        .inspect_image(&tag)
        .await
        .map_err(|error| image_failure("inspect imported image", error))?;
    let local_id = loaded.id.as_ref().ok_or(Failure::Image)?;
    if *local_id != image.config && *local_id != image.manifest {
        return Err(Failure::Image);
    }
    super::verify_image_config(&loaded)?;
    Ok(Candidate {
        local_id: local_id.clone(),
        image,
        daemon,
        base: bundle.1,
        recipe: bundle.2,
        elapsed_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
    })
}
