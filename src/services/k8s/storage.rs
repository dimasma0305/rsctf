use k8s_openapi::api::core::v1::Pod;

use crate::utils::error::{AppError, AppResult};

/// Admission can add storage after the platform submits a Pod. Inspect the
/// persisted spec, including for terminal Pods recovered by a retried launch.
pub(super) fn check_replacement(pod: &Pod) -> AppResult<()> {
    let spec = pod
        .spec
        .as_ref()
        .ok_or_else(|| AppError::conflict("Missing A&D Pod specification"))?;
    if spec.volumes.as_ref().is_some_and(|v| !v.is_empty())
        || spec
            .containers
            .iter()
            .chain(spec.init_containers.iter().flatten())
            .any(|c| {
                c.volume_mounts.as_ref().is_some_and(|v| !v.is_empty())
                    || c.volume_devices.as_ref().is_some_and(|v| !v.is_empty())
                    || c.security_context.as_ref().and_then(|s| s.privileged) == Some(true)
            })
        || spec
            .ephemeral_containers
            .as_ref()
            .is_some_and(|c| !c.is_empty())
    {
        return Err(AppError::conflict(
            crate::services::container::stateless::MOUNT,
        ));
    }
    Ok(())
}
