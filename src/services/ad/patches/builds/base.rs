//! A registry manifest digest approves a starter. Docker archives are bound
//! to a different digest, the daemon-local image configuration ID.
use super::Failure;
use crate::services::{challenge_builds, challenge_images, container::docker_installation_scope};
use bollard::{models::ImageInspect, Docker};

fn local_endpoint(host: Option<&str>) -> bool {
    host.is_none_or(|s| s.starts_with("unix:///"))
}

pub(crate) fn local_docker() -> Result<Docker, Failure> {
    // Bollard otherwise silently falls back to the default socket for TCP.
    let host = std::env::var_os("DOCKER_HOST");
    if !local_endpoint(host.as_ref().map(|s| s.to_str().unwrap_or_default())) {
        return Err(Failure::Unavailable);
    }
    Docker::connect_with_local_defaults().map_err(|_| Failure::Unavailable)
}

pub(super) struct ApprovedBase {
    pub reference: String,
    canonical: String,
    require_labels: bool,
}

impl ApprovedBase {
    pub(super) fn new(
        reference: String,
        configured: Option<&str>,
        archive_build: bool,
    ) -> Result<Self, Failure> {
        if reference.trim() != reference
            || configured.is_some_and(|image| image.trim().starts_with("worker://"))
            || !(challenge_images::is_local_image_id(&reference)
                || challenge_images::is_repository_digest(&reference))
        {
            return Err(Failure::Base);
        }
        // The configured tag only identifies the owner. Never inspect or pull it.
        let managed = configured.and_then(challenge_builds::canonical_managed_image_tag);
        Ok(Self {
            reference,
            require_labels: archive_build && managed.is_some(),
            canonical: managed
                .unwrap_or_else(|| challenge_builds::canonical_image_reference(configured)),
        })
    }

    fn checked_id<'a>(&self, image: &'a ImageInspect) -> Result<&'a str, Failure> {
        if !challenge_images::inspect_matches_immutable_reference(image, &self.reference) {
            return Err(Failure::Base);
        }
        let config = image.config.as_ref().ok_or(Failure::Base)?;
        if config.volumes.as_ref().is_some_and(|v| !v.is_empty()) {
            return Err(Failure::PersistentVolumes);
        }
        challenge_images::validate_image_ownership_labels(
            image,
            &docker_installation_scope(),
            &self.canonical,
            self.require_labels,
        )
        .map_err(|_| Failure::Base)?;
        challenge_images::inspected_local_image_id(image)
            .filter(|id| id.trim() == *id)
            .ok_or(Failure::Base)
    }

    pub(super) async fn resolve(&self, docker: &Docker, expanded: u64) -> Result<String, Failure> {
        let mut image = docker
            .inspect_image(&self.reference)
            .await
            .map_err(|_| Failure::Base)?;
        let id = self.checked_id(&image)?.to_owned();
        if id != self.reference {
            // Recheck both identities on the exact object we will export.
            image = docker.inspect_image(&id).await.map_err(|_| Failure::Base)?;
            if self.checked_id(&image)? != id {
                return Err(Failure::Base);
            }
        }
        if image.size.is_some_and(|size| size > expanded as i64) {
            return Err(Failure::BaseTooLarge);
        }
        Ok(id)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::services::container::{IMAGE_REFERENCE_LABEL, IMAGE_SCOPE_LABEL};

    #[test]
    fn only_local_docker_and_immutable_starters_are_eligible() {
        assert!(local_endpoint(None));
        assert!(local_endpoint(Some("unix:///var/run/docker.sock")));
        for endpoint in [
            "tcp://localhost:2375",
            "ssh://remote",
            "unix://remote/docker.sock",
        ] {
            assert!(!local_endpoint(Some(endpoint)));
        }
        let hash = "a".repeat(64);
        let worker = format!("worker://{}/sha256:{hash}", uuid::Uuid::nil());
        assert!(matches!(
            ApprovedBase::new(
                format!("registry.example/starter@sha256:{hash}"),
                Some(&worker),
                false
            ),
            Err(Failure::Base)
        ));
        for reference in [
            "example/starter:latest".into(),
            "example/starter".into(),
            format!("example/starter:tag@sha256:{hash}"),
            "example/starter@sha256:bad".into(),
            worker,
        ] {
            assert!(matches!(
                ApprovedBase::new(reference, None, false),
                Err(Failure::Base)
            ));
        }
    }

    #[test]
    fn digest_and_local_config_both_require_exact_identity() {
        let id = format!("sha256:{}", "a".repeat(64));
        let digest = format!("localhost:5000/test/starter@sha256:{}", "b".repeat(64));
        let base = ApprovedBase::new(digest.clone(), None, false).unwrap();
        let local = ApprovedBase::new(id.clone(), None, false).unwrap();
        let mut image = ImageInspect {
            id: Some(id.clone()),
            config: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(local.checked_id(&image), Ok(id.as_str()));
        image.config.as_mut().unwrap().volumes = Some(std::collections::HashMap::from([(
            "/data".to_string(),
            Default::default(),
        )]));
        assert_eq!(local.checked_id(&image), Err(Failure::PersistentVolumes));
        image.config.as_mut().unwrap().volumes = None;
        assert_eq!(base.checked_id(&image), Err(Failure::Base));
        image.repo_digests = Some(vec![
            digest.replace("/test/", "/other/"),
            digest.replace('b', "c"),
        ]);
        assert_eq!(base.checked_id(&image), Err(Failure::Base));
        image.repo_digests.as_mut().unwrap().push(digest);
        assert_eq!(base.checked_id(&image), Ok(id.as_str()));
        for invalid in [None, Some("sha256:short".into())] {
            image.id = invalid;
            assert_eq!(base.checked_id(&image), Err(Failure::Base));
        }
        image.id = Some(format!("sha256:{}", "c".repeat(64)));
        assert_eq!(local.checked_id(&image), Err(Failure::Base));
    }

    #[test]
    fn digest_does_not_override_image_ownership() {
        let id = format!("sha256:{}", "a".repeat(64));
        let digest = format!("registry.example/starter@sha256:{}", "b".repeat(64));
        let configured = Some("rsctf/example:latest");
        let managed = ApprovedBase::new(digest.clone(), configured, true).unwrap();
        let pulled = ApprovedBase::new(digest.clone(), configured, false).unwrap();
        let mut image = ImageInspect {
            id: Some(id.clone()),
            config: Some(Default::default()),
            repo_digests: Some(vec![digest]),
            ..Default::default()
        };
        assert_eq!(managed.checked_id(&image), Err(Failure::Base));
        assert_eq!(pulled.checked_id(&image), Ok(id.as_str()));
        let scope = docker_installation_scope();
        for (owner, reference) in [
            (scope.clone(), None),
            (format!("{scope}-other"), Some(managed.canonical.clone())),
            (scope.clone(), Some("docker.io/rsctf/other:latest".into())),
            (scope.clone(), Some(managed.canonical.clone())),
        ] {
            let mut labels = std::collections::HashMap::from([(IMAGE_SCOPE_LABEL.into(), owner)]);
            let valid = labels[IMAGE_SCOPE_LABEL] == scope
                && reference.as_ref() == Some(&managed.canonical);
            if let Some(reference) = reference {
                labels.insert(IMAGE_REFERENCE_LABEL.into(), reference);
            }
            image.config.get_or_insert_default().labels = Some(labels);
            assert_eq!(managed.checked_id(&image).is_ok(), valid);
            assert_eq!(pulled.checked_id(&image).is_ok(), valid);
        }
    }
}
