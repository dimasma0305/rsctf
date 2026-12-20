//! Native queue coordinator. Compilation runs in disposable rootless BuildKit containers.
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod archive;
mod base;
pub(crate) use base::local_docker;
mod diagnostics;
mod limits;
mod oci;
mod queue;
mod runner;
pub use runner::check_builder;
#[cfg(test)]
mod runtime_tests;
#[cfg(test)]
mod size_tests;
mod spool;
#[cfg(test)]
pub(crate) mod tests;

use crate::app_state::SharedState;
use sqlx::{Connection, PgConnection};
use std::time::{Duration, Instant};
use tokio::{sync::watch, task::JoinHandle};

pub(crate) const PROFILE: &str = "rsctf-native-rootless-v1";
pub(crate) const DEADLINE: Duration = Duration::from_secs(300);
pub(crate) use archive::validate_recipe;
pub(crate) use queue::enqueue;
pub(crate) use queue::profile;

pub(crate) async fn verify_local_image(
    st: &SharedState,
    expected: &str,
    profile: Option<&str>,
    handle: Option<&str>,
    image: &str,
) -> crate::utils::error::AppResult<()> {
    let unavailable = || {
        crate::utils::error::AppError::conflict(
            "The verified patch image is unavailable on this runtime",
        )
    };
    if expected.trim().is_empty()
        || !crate::services::challenge_images::is_local_image_id(image)
        || !local_runtime(st, profile, handle)
    {
        return Err(unavailable());
    }
    let docker = base::local_docker().map_err(|_| unavailable())?;
    if docker
        .info()
        .await
        .map_err(|_| unavailable())?
        .id
        .as_deref()
        != Some(expected)
    {
        return Err(unavailable());
    }
    let inspected = docker
        .inspect_image(image)
        .await
        .map_err(|_| unavailable())?;
    if inspected.id.as_deref() != Some(image) {
        return Err(unavailable());
    }
    crate::services::container::stateless::check_image(&inspected, image)
}

pub(super) fn verify_image_config(image: &bollard::models::ImageInspect) -> Result<(), Failure> {
    let config = image.config.as_ref().ok_or(Failure::Image)?;
    if config.volumes.as_ref().is_some_and(|v| !v.is_empty()) {
        return Err(Failure::PersistentVolumes);
    }
    if config
        .env
        .iter()
        .flatten()
        .any(|entry| crate::services::container::stateless::declares_flag(entry))
    {
        return Err(Failure::Image);
    }
    Ok(())
}

fn local_runtime(st: &SharedState, profile: Option<&str>, handle: Option<&str>) -> bool {
    use crate::services::{
        challenge_images, container::ContainerBackendKind, worker::WorkerHandle,
    };
    let (Ok(backend), Some(handle)) = (st.containers.profile_backend_kind(profile), handle) else {
        return false;
    };
    // Even a portable starter produces a daemon-local candidate.
    challenge_images::supports_local_image_ids(
        backend,
        st.config.runtime_role,
        challenge_images::shared_docker_daemon_acknowledged(),
    ) && !handle.is_empty()
        && matches!(WorkerHandle::from_backend_id(handle), Ok(None))
        && matches!(
            st.containers.runtime_backend_kind(handle),
            Ok(ContainerBackendKind::Docker)
        )
}

/// Fixed public error codes. Tool output can contain private source and credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unavailable,
    Source,
    Base,
    Recipe,
    Build,
    Image,
    PersistentVolumes,
    Timeout,
    Storage,
    BaseTooLarge,
    OutputTooLarge,
    StorageLimit,
    MemoryLimit,
    Capacity,
    Configuration,
}
impl Failure {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "BuilderUnavailable",
            Self::Source => "SourceRejected",
            Self::Base => "BaseUnavailable",
            Self::Recipe => "RecipeRejected",
            Self::Build => "CompilationFailed",
            Self::PersistentVolumes => "PersistentVolumes",
            Self::Image => "ImageRejected",
            Self::Timeout => "BuildTimeout",
            Self::Storage => "BuildStorageFailed",
            Self::BaseTooLarge => "BaseImageTooLarge",
            Self::OutputTooLarge => "OutputImageTooLarge",
            Self::StorageLimit => "BuildStorageExceeded",
            Self::MemoryLimit => "BuildMemoryExceeded",
            Self::Capacity => "BuildCapacityUnavailable",
            Self::Configuration => "BuildConfigurationInvalid",
        }
    }
}

pub(crate) fn start(st: SharedState, mut shutdown: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                result = run_pass(&st) => {
                    if result.is_err() {
                        tracing::warn!("Native patch coordinator could not complete its database pass");
                    }
                }
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
    })
}

async fn run_pass(st: &SharedState) -> anyhow::Result<()> {
    // Detach so cancellation closes the session instead of returning advisory
    // locks to the pool. One build at a time across cooperating replicas.
    let mut db: PgConnection = st.pg().acquire().await?.detach();
    let owned: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock(1734271014,0)")
        .fetch_one(&mut db)
        .await?;
    if !owned {
        return Ok(());
    }
    // Cleanup failure fails the next admitted job without selecting a weaker backend.
    let maintenance = tokio::time::timeout(Duration::from_secs(15), runner::reap(&mut db))
        .await
        .unwrap_or(Err(Failure::Unavailable));
    if matches!(maintenance, Ok(false)) {
        return Ok(());
    }
    let Some(challenge) = queue::next_challenge(&mut db).await? else {
        return Ok(());
    };
    if !queue::register(&mut db, challenge).await? {
        return Ok(());
    }
    let Some(job) = queue::claim(&mut db, challenge).await? else {
        return Ok(());
    };
    let started = Instant::now();
    let result = match maintenance {
        Err(reason) => Err(reason),
        Ok(_) => tokio::time::timeout(DEADLINE, process(st, &mut db, &job))
            .await
            .unwrap_or(Err(Failure::Timeout)),
    };
    if let Err(failure) = result {
        let elapsed = started.elapsed();
        report_failure(st, challenge, &job, failure, elapsed);
        queue::fail(&mut db, &job, failure, elapsed).await?;
    }
    db.close().await?;
    Ok(())
}

fn report_failure(
    st: &SharedState,
    challenge: i32,
    job: &queue::Job,
    failure: Failure,
    elapsed: Duration,
) {
    crate::services::error_inbox::capture::linked_failure(
        st,
        "Build",
        failure.code(),
        job.attempt,
        job.error_session_hash.clone(),
        crate::services::error_inbox::Context {
            trace: Some(crate::services::error_inbox::trace::Trace::patch(
                job.service_id,
                job.revision,
                elapsed,
            )),
            request_id: job.error_request_id,
            job_id: Some(job.attempt),
            game_id: Some(job.game_id),
            challenge_id: Some(challenge),
            ..Default::default()
        },
    );
}

async fn process(st: &SharedState, db: &mut PgConnection, job: &queue::Job) -> Result<(), Failure> {
    queue::phase(db, job, "Preparing")
        .await
        .map_err(|_| Failure::Storage)?;
    let source = super::claimed_source(st.pg(), job.attempt, job.claim)
        .await
        .map_err(|_| Failure::Source)?;
    let inputs = queue::inputs(db, job).await.map_err(|_| Failure::Source)?;
    if !local_runtime(
        st,
        inputs.runtime_profile.as_deref(),
        inputs.container_id.as_deref(),
    ) {
        return Err(Failure::Unavailable);
    }
    // Resolve the profile-routed handle through the manager's scoped Docker
    // inspection. A matching base on another daemon is not proof of ownership.
    st.containers
        .resolve_interactive_exec_target(
            inputs.container_id.as_deref().ok_or(Failure::Unavailable)?,
        )
        .await
        .map_err(|_| Failure::Unavailable)?;
    let context = tokio::task::spawn_blocking(move || archive::context(source, inputs))
        .await
        .map_err(|_| Failure::Source)??;
    queue::phase(db, job, "Building")
        .await
        .map_err(|_| Failure::Storage)?;
    let candidate = runner::build(
        job.attempt,
        context,
        std::path::Path::new(&st.config.storage_root),
    )
    .await?;
    queue::phase(db, job, "Verifying")
        .await
        .map_err(|_| Failure::Storage)?;
    queue::publish(db, job, candidate)
        .await
        .map_err(|_| Failure::Storage)
}
