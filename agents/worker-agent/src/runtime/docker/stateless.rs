use super::*;
use bollard::models::{ContainerSummary, ImageInspect};

fn conflict() -> RuntimeError {
    RuntimeError::new(CommandErrorCode::SpecConflict,"Persistent or unknown storage. Preserve existing data and recreate the service from a stateless starter.")
}

pub(super) fn check_image(image: &ImageInspect) -> Result<(), RuntimeError> {
    let config = image.config.as_ref().ok_or_else(conflict)?;
    if config.volumes.as_ref().is_some_and(|v| !v.is_empty()) {
        return Err(RuntimeError::new(
            CommandErrorCode::SpecConflict,
            "Hosted A&D ZIP-patch images must not declare persistent volumes",
        ));
    }
    if config
        .env
        .iter()
        .flatten()
        .any(|entry| entry.split('=').next() == Some("RSCTF_FLAG"))
    {
        return Err(RuntimeError::new(
            CommandErrorCode::SpecConflict,
            "Hosted A&D images must not set RSCTF_FLAG. Read the file at RSCTF_FLAG_FILE instead.",
        ));
    }
    Ok(())
}

impl DockerRuntime {
    pub(super) async fn check_existing_mounts(
        &self,
        containers: &[ContainerSummary],
    ) -> Result<(), RuntimeError> {
        for container in containers {
            self.inspect_stateless_environment(container.id.as_deref().ok_or_else(conflict)?)
                .await?;
        }
        Ok(())
    }

    /// Same-generation retries must check Docker's effective environment
    /// even if the older assignment still has a matching spec hash.
    pub(super) async fn check_hosted_launch(
        &self,
        id: Option<&str>,
        flag_path: Option<&str>,
    ) -> Result<(), RuntimeError> {
        let env = self
            .inspect_stateless_environment(id.ok_or_else(conflict)?)
            .await?;
        if !rsctf_worker_protocol::hosted_docker_environment_matches(&env, flag_path) {
            return Err(RuntimeError::new(
                CommandErrorCode::SpecConflict,
                "Hosted A&D requires file-only flag delivery. Replace the legacy service with a new stateless generation.",
            ));
        }
        Ok(())
    }

    async fn inspect_stateless_environment(&self, id: &str) -> Result<Vec<String>, RuntimeError> {
        let info = self
            .admission
            .read("inspect_container", self.docker.inspect_container(id, None))
            .await?
            .map_err(|_| conflict())?;
        let (Some(config), Some(host), Some(mounts)) = (info.config, info.host_config, info.mounts)
        else {
            return Err(conflict());
        };
        if host.privileged != Some(false)
            || !mounts.is_empty()
            || config.volumes.is_some_and(|v| !v.is_empty())
            || host.volumes_from.is_some_and(|v| !v.is_empty())
            || host.binds.is_some_and(|v| !v.is_empty())
            || host.mounts.is_some_and(|v| !v.is_empty())
            || host.tmpfs.is_some_and(|v| !v.is_empty())
        {
            return Err(conflict());
        }
        Ok(config.env.unwrap_or_default())
    }
}

#[test]
fn worker_rejects_an_image_with_a_baked_in_flag() {
    let image = |entry: &str| {
        serde_json::from_value(serde_json::json!({"Config":{"Env":[entry]}})).unwrap()
    };
    assert!(check_image(&image("RSCTF_FLAG=fixture")).is_err());
    assert!(check_image(&image("RSCTF_FLAG_FILE=/flag")).is_ok());
}

#[test]
fn worker_checks_declared_volumes_before_replacing_a_generation() {
    let image: ImageInspect =
        serde_json::from_value(serde_json::json!({"Config":{"Volumes":{"/data":{}}}})).unwrap();
    assert!(check_image(&image).is_err());
    assert!(check_image(&ImageInspect::default()).is_err());
}
