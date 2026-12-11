//! Read-only preflight through the artifact's exact interpreter. Keep checker
//! startup code and wheel startup hooks outside the preparation process.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::{path::Path, process::Stdio, time::Duration};

use crate::utils::error::{AppError, AppResult};

pub(super) async fn check(revision: &Path, pins: &[String]) -> AppResult<()> {
    let interpreter = revision.join("venv/bin/python3");
    let python = tokio::fs::canonicalize(&interpreter).await;
    let platform_python = tokio::fs::canonicalize("/usr/bin/python3").await;
    if !matches!((python, platform_python), (Ok(python), Ok(platform)) if python == platform) {
        return Err(AppError::bad_request(
            "Checker preparation found an invalid Python interpreter",
        ));
    }
    let mut command = tokio::process::Command::new(interpreter);
    command
        .args(["-I", "-S", "-B", "-c", include_str!("preflight.py")])
        .arg(revision)
        .args(pins)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| {
        AppError::bad_request("Checker preparation could not start the virtual environment")
    })?;
    match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) if status.code() == Some(4) => Err(AppError::bad_request(
            "Checker preparation found a missing or incompatible pinned dependency",
        )),
        Ok(Ok(status)) if status.code() == Some(5) => Err(AppError::internal(
            "Checker preparation requires the platform Python packaging library",
        )),
        Ok(_) => Err(AppError::bad_request(
            "Checker preparation found an invalid entry point or unresolved startup import",
        )),
        Err(_) => {
            let _ = child.kill().await;
            Err(AppError::bad_request(
                "Checker preparation verification timed out",
            ))
        }
    }
}

/// Validate and reuse a checker revision that a previous approval attempt
/// published while the challenge remained inert (for example, because its image
/// build failed). Only platform-managed immutable revision paths are accepted.
pub(crate) async fn validate_prepared_checker_revision(
    storage_root: &Path,
    revision: &str,
) -> AppResult<()> {
    validate_retained_checker(storage_root, revision, true).await
}

/// Manually provisioned checker directories can use an older layout, but
/// still need to be inside checker storage and pass the same preflight.
pub(crate) async fn validate_checker_environment(
    storage_root: &Path,
    revision: &str,
) -> AppResult<()> {
    validate_retained_checker(storage_root, revision, false).await
}

async fn validate_retained_checker(
    storage_root: &Path,
    revision: &str,
    require_revision: bool,
) -> AppResult<()> {
    let managed_root = tokio::fs::canonicalize(storage_root.join("checkers"))
        .await
        .map_err(|error| AppError::internal(format!("checker root unavailable: {error}")))?;
    let revision = tokio::fs::canonicalize(revision)
        .await
        .map_err(|error| AppError::bad_request(format!("prepared checker unavailable: {error}")))?;
    let relative = revision.strip_prefix(&managed_root).map_err(|_| {
        AppError::bad_request("prepared checker is outside managed checker storage")
    })?;
    let components: Vec<_> = relative.components().collect();
    let valid_shape = components.len() == 4
        && components[0]
            .as_os_str()
            .to_str()
            .is_some_and(|id| id.parse::<i32>().is_ok_and(|id| id > 0))
        && matches!(components[1], std::path::Component::Normal(_))
        && components[2].as_os_str() == "revisions"
        && components[3].as_os_str().to_str().is_some_and(|value| {
            value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    if (require_revision && !valid_shape)
        || !revision.join("src/run.py").is_file()
        || !revision.join("venv/bin/python3").is_file()
    {
        return Err(AppError::bad_request(
            "prepared checker revision is incomplete or invalid",
        ));
    }
    let _lease = super::super::checker_gc::acquire_checker_execution_lease(&revision)
        .map_err(|_| AppError::bad_request("Prepared checker is unavailable"))?;
    let pins = if revision.join("requirements.pins").is_file() {
        super::read_requirements_file(&revision.join("requirements.pins")).await?
    } else {
        super::read_checker_requirements(&revision.join("src")).await?
    };
    check(&revision, &pins).await
}
