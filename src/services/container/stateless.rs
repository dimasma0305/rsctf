use crate::services::ad::maintenance::database_error;
use crate::utils::error::{AppError, AppResult};
use bollard::models::{ContainerInspectResponse, ImageInspect};

pub(crate) const VOLUMES: &str = "Hosted A&D ZIP-patch images must not declare persistent volumes";
pub(crate) const MOUNT: &str = "Persistent or unknown A&D storage detected. An administrator must preserve existing data and recreate the service from a stateless starter.";

/// Use only the approved identity on the local build daemon. In particular,
/// never resolve a tag or fall back from a remote worker to another daemon.
pub(crate) async fn inspect_approved(approved: &str) -> AppResult<()> {
    use crate::services::challenge_images::{is_local_image_id, is_repository_digest};
    if approved.trim() != approved
        || !(is_local_image_id(approved) || is_repository_digest(approved))
    {
        return Err(AppError::conflict(
            "Hosted A&D requires an immutable image that can be inspected",
        ));
    }
    let unavailable = || {
        AppError::unavailable("Cannot inspect the approved hosted A&D image on the build daemon. Stage the exact digest before continuing.")
    };
    let docker = crate::services::ad::patches::builds::local_docker().map_err(|_| unavailable())?;
    let image = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        docker.inspect_image(approved),
    )
    .await
    .map_err(|_| unavailable())?
    .map_err(|_| unavailable())?;
    check_image(&image, approved)
}

pub(crate) fn check_image(image: &ImageInspect, approved: &str) -> AppResult<()> {
    if approved.trim() != approved
        || !crate::services::challenge_images::inspect_matches_immutable_reference(image, approved)
    {
        return Err(AppError::conflict(
            "Cannot verify the approved hosted A&D image",
        ));
    }
    let config = image
        .config
        .as_ref()
        .ok_or_else(|| AppError::conflict("Missing hosted A&D image configuration"))?;
    if config.volumes.as_ref().is_some_and(|v| !v.is_empty()) {
        return Err(AppError::conflict(VOLUMES));
    }
    Ok(())
}

// Accept only the exact, bounded tmpfs of the platform's restricted profile.
pub(super) fn check_container(info: &ContainerInspectResponse) -> AppResult<()> {
    let (Some(config), Some(host), Some(mounts)) = (&info.config, &info.host_config, &info.mounts)
    else {
        return Err(AppError::conflict(MOUNT));
    };
    let restricted = super::docker::restricted_profile_matches(info, true);
    if host.privileged != Some(false)
        || config.volumes.as_ref().is_some_and(|v| !v.is_empty())
        || host.binds.as_ref().is_some_and(|v| !v.is_empty())
        || host.volumes_from.as_ref().is_some_and(|v| !v.is_empty())
        || host.mounts.as_ref().is_some_and(|v| !v.is_empty())
        || (!restricted && host.tmpfs.as_ref().is_some_and(|v| !v.is_empty()))
        || mounts.iter().any(|m| {
            !restricted
                || m.typ != Some(bollard::models::MountPointTypeEnum::TMPFS)
                || !m
                    .destination
                    .as_ref()
                    .is_some_and(|path| super::docker::restricted_tmpfs_mounts().contains_key(path))
        })
    {
        return Err(AppError::conflict(MOUNT));
    }
    Ok(())
}

pub(crate) async fn supports_patch_activation(
    state: &crate::app_state::SharedState,
    service: i32,
    profile: Option<&str>,
    donor: Option<&str>,
) -> AppResult<bool> {
    if state
        .containers
        .supports_ad_patch_activation(profile, donor)
    {
        return Ok(true);
    }
    if let Some(handle) = donor.and_then(crate::services::worker::parse_worker_handle) {
        if profile.is_some() {
            return Ok(false);
        }
        // A legacy manually assigned worker may have no private listener.
        // Keep activation unavailable until its exact endpoint can be recovered.
        return sqlx::query_scalar(
            r#"SELECT EXISTS(SELECT 1 FROM "AdWorkerRelays" e
                JOIN "WorkerWorkloads" w ON w.id=e.workload_id AND w.assignment_id=$3
                JOIN "AdTeamServices" s USING(participation_id,challenge_id)
                WHERE s.id=$1 AND e.workload_id=$2 AND w.owner_kind='ad-team-service'
                AND w.owner_key=concat('ad-service:',e.participation_id,':',e.challenge_id)
                AND e.ready_until>clock_timestamp())"#,
        )
        .bind(service)
        .bind(handle.workload_id)
        .bind(handle.assignment_id)
        .fetch_one(state.pg())
        .await
        .map_err(database_error);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn inspect_requires_positive_mount_evidence_and_never_trusts_a_bind() {
        let mut inspect = json!({"Config":{},"HostConfig":{"Privileged":false},"Mounts":[]});
        let check = |value| check_container(&serde_json::from_value(value).unwrap());
        assert!(check(inspect.clone()).is_ok());
        for mount in [
            json!({"Type":"volume","Destination":"/data"}),
            json!({"Type":"bind","Source":"/var/run/docker.sock"}),
            json!({}),
        ] {
            let mut value = inspect.clone();
            value["Mounts"] = json!([mount]);
            assert!(check(value).is_err());
        }
        for (key, value) in [
            ("Binds", json!(["/tmp:/app"])),
            ("Privileged", json!(true)),
            ("VolumesFrom", json!(["legacy"])),
        ] {
            let mut modified = inspect.clone();
            modified["HostConfig"][key] = value;
            assert!(check(modified).is_err());
        }
        inspect.as_object_mut().unwrap().remove("Mounts");
        assert!(check(inspect).is_err());
    }
}
