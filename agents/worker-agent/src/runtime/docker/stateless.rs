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
    Ok(())
}

impl DockerRuntime {
    pub(super) async fn check_existing_mounts(
        &self,
        containers: &[ContainerSummary],
    ) -> Result<(), RuntimeError> {
        for container in containers {
            self.check_stateless(container.id.as_deref().ok_or_else(conflict)?)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn check_stateless(&self, id: &str) -> Result<(), RuntimeError> {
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
        Ok(())
    }
}

#[test]
fn worker_checks_declared_volumes_before_replacing_a_generation() {
    let image: ImageInspect =
        serde_json::from_value(serde_json::json!({"Config":{"Volumes":{"/data":{}}}})).unwrap();
    assert!(check_image(&image).is_err());
    assert!(check_image(&ImageInspect::default()).is_err());
}
