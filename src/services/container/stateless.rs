use crate::services::ad::maintenance::database_error;
use crate::utils::error::{AppError, AppResult};
use bollard::models::{ContainerInspectResponse, ImageInspect};

pub(crate) const VOLUMES: &str = "Hosted A&D ZIP-patch images must not declare persistent volumes";
pub(crate) const FLAG_ENV_CONFLICT: &str = "Hosted A&D requires file-only flag delivery. Replace the legacy service with a new stateless generation.";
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

pub(crate) fn declares_flag(entry: &str) -> bool {
    entry.split('=').next() == Some(super::FLAG_ENV)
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
    if config
        .env
        .iter()
        .flatten()
        .any(|entry| declares_flag(entry))
    {
        return Err(AppError::conflict(
            "Hosted A&D images must not set RSCTF_FLAG. Read the file at RSCTF_FLAG_FILE instead.",
        ));
    }
    Ok(())
}

/// Apply the flag contract to the destination only. A legacy donor must
/// remain eligible for safe replacement after its mounts are verified.
pub(super) fn check_launch(
    info: &ContainerInspectResponse,
    spec: &super::ContainerSpec,
) -> AppResult<()> {
    check_container(info)?;
    if spec.ad_network.is_some() {
        let env = info
            .config
            .as_ref()
            .and_then(|config| config.env.as_deref())
            .unwrap_or_default();
        if !rsctf_worker_protocol::hosted_docker_environment_matches(env, spec.flag_file_target()) {
            return Err(AppError::conflict(FLAG_ENV_CONFLICT));
        }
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
    fn hosted_image_may_declare_the_flag_path_only() {
        let id = format!("sha256:{}", "a".repeat(64));
        let check = |entry: &str| {
            let image =
                serde_json::from_value(json!({"Id": id, "Config": {"Env": [entry]}})).unwrap();
            check_image(&image, &id)
        };
        assert!(check("RSCTF_FLAG_FILE=/flag").is_ok());
        for entry in ["RSCTF_FLAG", "RSCTF_FLAG=", "RSCTF_FLAG=private-fixture"] {
            let message = check(entry).unwrap_err().to_string();
            assert!(message.contains("RSCTF_FLAG") && !message.contains("private-fixture"));
        }
    }

    #[test]
    fn hosted_launch_checks_effective_env_without_blocking_legacy_retirement() {
        let spec = super::super::ContainerSpec::ad_service(
            "fixture".into(),
            super::super::ContainerResourceLimits {
                memory_limit: 128,
                cpu_count: 1,
                storage_limit: 64,
            },
            8080,
            7,
            false,
        );
        let inspect = |env: Vec<&str>| {
            serde_json::from_value::<ContainerInspectResponse>(json!({
                "Config":{"Env":env},"HostConfig":{"Privileged":false},"Mounts":[]
            }))
            .unwrap()
        };
        let path = "RSCTF_FLAG_FILE=/flag";
        assert!(check_launch(&inspect(vec![path, "RSCTF_TEAM_ID=7"]), &spec).is_ok());
        for env in [
            vec![],
            vec![path, path],
            vec!["RSCTF_FLAG_FILE=/old"],
            vec![path, "RSCTF_FLAG=private-fixture"],
        ] {
            let donor = inspect(env);
            assert!(check_container(&donor).is_ok());
            let error = check_launch(&donor, &spec).unwrap_err().to_string();
            assert!(error.contains(FLAG_ENV_CONFLICT) && !error.contains("private-fixture"));
        }
    }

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
