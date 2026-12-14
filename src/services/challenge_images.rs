//! Immutable challenge-image references shared by every provisioning path.
//!
//! `container_image` is organizer configuration and may contain a mutable tag.
//! Runtime workloads must instead use the exact reference recorded by a
//! successful build/pull in `build_image_digest`.

use crate::app_state::SharedState;
use crate::models::data::game_challenge;
use crate::models::internal::configs::RuntimeRole;
use crate::services::container::ContainerBackendKind;
use crate::utils::enums::ChallengeBuildStatus;
use crate::utils::error::{AppError, AppResult};
use bollard::models::ImageInspect;
use rsctf_worker_protocol::is_valid_registry_repository;
use uuid::Uuid;

fn valid_sha256(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// A daemon-local immutable image id (`sha256:…`). It is safe only when the
/// builder and every runtime owner genuinely address the same Docker daemon.
pub(crate) fn is_local_image_id(reference: &str) -> bool {
    valid_sha256(reference.trim())
}

/// A portable OCI/Docker repository digest (`registry/name@sha256:…`).
pub(crate) fn is_repository_digest(reference: &str) -> bool {
    let reference = reference.trim();
    let Some((repository, digest)) = reference.rsplit_once('@') else {
        return false;
    };
    is_valid_registry_repository(repository) && valid_sha256(digest)
}

pub(crate) fn inspected_local_image_id(inspected: &ImageInspect) -> Option<&str> {
    inspected
        .id
        .as_deref()
        .filter(|image_id| is_local_image_id(image_id))
}

pub(crate) fn inspect_matches_immutable_reference(
    inspected: &ImageInspect,
    immutable_reference: &str,
) -> bool {
    let immutable_reference = immutable_reference.trim();
    if is_local_image_id(immutable_reference) {
        return inspected_local_image_id(inspected)
            .is_some_and(|image_id| image_id.eq_ignore_ascii_case(immutable_reference));
    }
    is_repository_digest(immutable_reference)
        && inspected
            .repo_digests
            .as_ref()
            .into_iter()
            .flatten()
            .any(|digest| {
                digest == immutable_reference
                    || (is_repository_digest(digest)
                        && docker_repository_key(digest)
                            == docker_repository_key(immutable_reference))
            })
}

/// Docker can omit the default registry from RepoDigests after an explicitly
/// qualified pull. Keep the full path and digest. A first component naming a
/// different registry must never become equivalent to a Docker Hub namespace.
fn docker_repository_key(reference: &str) -> &str {
    let Some(short) = reference.strip_prefix("docker.io/") else {
        return reference;
    };
    match short.split_once('/') {
        Some((namespace, _)) if namespace != "localhost" && !namespace.contains(['.', ':']) => {
            short
        }
        _ => reference,
    }
}

/// Pulled images normally have neither reserved label and can be owned by the
/// durable ledger. A partial/conflicting pair is always rejected; archive
/// builds set `required` and must carry both exact values.
pub(crate) fn validate_image_ownership_labels(
    inspected: &ImageInspect,
    installation_scope: &str,
    canonical_ref: &str,
    required: bool,
) -> Result<(), String> {
    let labels = inspected
        .config
        .as_ref()
        .and_then(|config| config.labels.as_ref());
    let scope = labels.and_then(|labels| labels.get(crate::services::container::IMAGE_SCOPE_LABEL));
    let reference =
        labels.and_then(|labels| labels.get(crate::services::container::IMAGE_REFERENCE_LABEL));
    match (scope, reference) {
        (None, None) if !required => Ok(()),
        (Some(scope), Some(reference))
            if scope == installation_scope && reference == canonical_ref =>
        {
            Ok(())
        }
        (None, None) => Err("Docker image is missing its rsctf ownership labels".to_string()),
        _ => Err(
            "Docker image ownership labels conflict with this installation or canonical tag"
                .to_string(),
        ),
    }
}

/// An immutable daemon-local image explicitly scoped to one enrolled worker.
/// This lets a private Linux Docker host run locally-built images without a
/// registry while preventing the scheduler from placing the id elsewhere.
/// Wire/config shape: `worker://<uuid>/sha256:<64 hex>`.
pub(crate) fn worker_local_image(reference: &str) -> Option<(Uuid, &str)> {
    let rest = reference.trim().strip_prefix("worker://")?;
    let (worker, image) = rest.split_once('/')?;
    let worker = Uuid::parse_str(worker).ok()?;
    valid_sha256(image).then_some((worker, image))
}

pub(crate) fn supports_local_image_ids(
    backend: ContainerBackendKind,
    role: RuntimeRole,
    shared_docker_daemon: bool,
) -> bool {
    backend == ContainerBackendKind::Docker && (role == RuntimeRole::All || shared_docker_daemon)
}

pub(crate) fn shared_docker_daemon_acknowledged() -> bool {
    std::env::var("RSCTF_SHARED_DOCKER_DAEMON")
        .ok()
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
}

/// Validate an already-pinned image against the current runtime topology.
/// Repository digests are portable. Bare image ids are deliberately limited to
/// the historical all-in-one Docker deployment or an explicitly acknowledged
/// shared-daemon split deployment.
pub(crate) fn validate_runtime_reference(
    reference: &str,
    backend: ContainerBackendKind,
    role: RuntimeRole,
    shared_docker_daemon: bool,
) -> AppResult<String> {
    let reference = reference.trim();
    if is_repository_digest(reference) {
        return Ok(reference.to_string());
    }
    if worker_local_image(reference).is_some() && backend == ContainerBackendKind::Worker {
        return Ok(reference.to_string());
    }
    if worker_local_image(reference).is_some() {
        return Err(AppError::bad_request(
            "A worker-scoped image can only run with RSCTF_CONTAINER_BACKEND=worker.",
        ));
    }
    if is_local_image_id(reference) && supports_local_image_ids(backend, role, shared_docker_daemon)
    {
        return Ok(reference.to_string());
    }
    if is_local_image_id(reference) {
        return Err(AppError::bad_request(
            "The challenge image is pinned to one Docker daemon. This topology requires a portable registry digest; rebuild from a registry image.",
        ));
    }
    Err(AppError::bad_request(
        "The challenge image has no valid immutable digest; rebuild it before provisioning.",
    ))
}

/// Resolve the only image reference a challenge workload may execute.
pub(crate) fn runtime_image_from_build_fields(
    st: &SharedState,
    build_status: i16,
    build_image_digest: Option<&str>,
) -> AppResult<String> {
    runtime_image_for_profile_fields(st, None, build_status, build_image_digest)
}

pub(crate) fn runtime_image_for_profile_fields(
    st: &SharedState,
    profile: Option<&str>,
    build_status: i16,
    build_image_digest: Option<&str>,
) -> AppResult<String> {
    if build_status != ChallengeBuildStatus::Success as i16 {
        return Err(AppError::bad_request(
            "The challenge image has not completed a successful immutable build/pull.",
        ));
    }
    let reference = build_image_digest
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            AppError::bad_request(
                "The successful legacy build has no immutable image digest; rebuild it before provisioning.",
            )
        })?;
    validate_runtime_reference(
        reference,
        st.containers.profile_backend_kind(profile)?,
        st.config.runtime_role,
        shared_docker_daemon_acknowledged(),
    )
}

/// Resolve the only image reference a challenge workload may execute.
pub(crate) fn runtime_image(
    st: &SharedState,
    challenge: &game_challenge::Model,
) -> AppResult<String> {
    runtime_image_with_pin(st, challenge, None)
}

/// A registered starter or prepared operation supplies its original immutable
/// reference. Validate it against the current profile even after a rebuild.
pub(crate) fn runtime_image_with_pin(
    st: &SharedState,
    challenge: &game_challenge::Model,
    pinned_image: Option<&str>,
) -> AppResult<String> {
    if remote_team_challenge(st, challenge) {
        return match pinned_image {
            Some(image) => validate_runtime_reference(
                image,
                ContainerBackendKind::Worker,
                st.config.runtime_role,
                false,
            ),
            None => runtime_worker_image(st, challenge),
        };
    }
    if challenge.runtime_profile.is_some() {
        crate::services::container::profiles::policy::validate_selection(
            st,
            challenge.runtime_profile.as_deref(),
            challenge.challenge_type,
            challenge.ad_self_hosted,
            challenge.workload_spec.is_some(),
            challenge.enable_traffic_capture,
        )?;
    }
    if let Some(image) = pinned_image {
        return validate_runtime_reference(
            image,
            st.containers
                .profile_backend_kind(challenge.runtime_profile.as_deref())?,
            st.config.runtime_role,
            shared_docker_daemon_acknowledged(),
        );
    }
    runtime_image_for_profile_fields(
        st,
        challenge.runtime_profile.as_deref(),
        challenge.build_status as i16,
        challenge.build_image_digest.as_deref(),
    )
}

/// On a hybrid installation an organizer can select a trusted worker by
/// using its scoped starter image. Portable patches stay on that assignment.
pub(crate) fn remote_team_challenge(st: &SharedState, challenge: &game_challenge::Model) -> bool {
    challenge.challenge_type == crate::utils::enums::ChallengeType::AttackDefense
        && !challenge.ad_self_hosted
        && challenge.runtime_profile.is_none()
        && st.containers.supports_worker_workloads()
        && (st.containers.backend_kind() == ContainerBackendKind::Worker
            || challenge
                .container_image
                .as_deref()
                .and_then(worker_local_image)
                .is_some())
}

/// Resolve a legacy single-container image that will be scheduled on the
/// trusted worker plane. Hybrid deployments deliberately use worker semantics
/// here even though their local A&D/KotH backend remains Docker/Kubernetes.
pub(crate) fn runtime_worker_image(
    st: &SharedState,
    challenge: &game_challenge::Model,
) -> AppResult<String> {
    if !st.containers.supports_worker_workloads() {
        return runtime_image(st, challenge);
    }
    if challenge.build_status != ChallengeBuildStatus::Success {
        return Err(AppError::bad_request(
            "The challenge image has not completed a successful immutable build/pull.",
        ));
    }
    let reference = challenge
        .build_image_digest
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            AppError::bad_request(
                "The successful legacy build has no immutable image digest; rebuild it before provisioning.",
            )
        })?;
    validate_runtime_reference(
        reference,
        ContainerBackendKind::Worker,
        st.config.runtime_role,
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stateless_inspection_accepts_dockers_qualified_hub_name_only_for_the_same_repository() {
        let image = ImageInspect {
            repo_digests: Some(vec![format!("org/service@{ID}"), REPO.into()]),
            ..Default::default()
        };
        let matches = |name: &str| inspect_matches_immutable_reference(&image, name);
        assert!(matches(&format!("docker.io/org/service@{ID}")));
        assert!(!matches(&format!("docker.io/other/service@{ID}")));
        assert!(!matches(&format!(
            "docker.io/org/service@sha256:{}",
            "c".repeat(64)
        )));
        assert!(!matches(&format!("docker.io/{REPO}")));
        assert!(!matches(&format!("other.example/org/service@{ID}")));
        assert!(!matches("docker.io/org/service:latest"));
    }

    const ID: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const REPO: &str =
        "registry.example/team/service@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const WORKER: &str = "worker://018f3c6a-d79b-7cc0-8f68-8fdbad0f57bb/sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    #[test]
    fn immutable_reference_shapes_are_strict() {
        assert!(is_local_image_id(ID));
        assert!(is_repository_digest(REPO));
        assert!(!is_repository_digest("service:latest"));
        assert!(!is_repository_digest("service@sha256:short"));
        assert!(!is_repository_digest(&format!(
            "service@forged@sha256:{}",
            "a".repeat(64)
        )));
        assert!(!is_repository_digest(&format!(
            "service\0forged@sha256:{}",
            "a".repeat(64)
        )));
        assert!(!is_repository_digest(&format!(
            "service:latest@sha256:{}",
            "a".repeat(64)
        )));
        assert!(!is_local_image_id("sha256:not-hex"));
        assert!(worker_local_image(WORKER).is_some());
        assert!(worker_local_image("worker://invalid/sha256:short").is_none());
    }

    #[test]
    fn ownership_inspect_requires_the_published_immutable_identity() {
        let inspected = ImageInspect {
            id: Some(ID.to_string()),
            repo_digests: Some(vec![REPO.to_string()]),
            ..Default::default()
        };
        assert!(inspect_matches_immutable_reference(&inspected, ID));
        assert!(inspect_matches_immutable_reference(&inspected, REPO));
        assert!(!inspect_matches_immutable_reference(
            &inspected,
            &format!("sha256:{}", "d".repeat(64))
        ));
        assert!(validate_image_ownership_labels(
            &inspected,
            "0123456789abcdef0123456789abcdef",
            "docker.io/rsctf/game/app:latest",
            false,
        )
        .is_ok());
        assert!(validate_image_ownership_labels(
            &inspected,
            "0123456789abcdef0123456789abcdef",
            "docker.io/rsctf/game/app:latest",
            true,
        )
        .is_err());
    }

    #[test]
    fn local_ids_are_rejected_outside_one_docker_daemon() {
        assert!(validate_runtime_reference(
            ID,
            ContainerBackendKind::Docker,
            RuntimeRole::All,
            false,
        )
        .is_ok());
        assert!(validate_runtime_reference(
            ID,
            ContainerBackendKind::Docker,
            RuntimeRole::Control,
            true,
        )
        .is_ok());
        assert!(validate_runtime_reference(
            ID,
            ContainerBackendKind::Docker,
            RuntimeRole::Control,
            false,
        )
        .is_err());
        assert!(validate_runtime_reference(
            ID,
            ContainerBackendKind::Kubernetes,
            RuntimeRole::Control,
            true,
        )
        .is_err());
        assert!(validate_runtime_reference(
            REPO,
            ContainerBackendKind::Kubernetes,
            RuntimeRole::Control,
            false,
        )
        .is_ok());
        assert!(validate_runtime_reference(
            WORKER,
            ContainerBackendKind::Worker,
            RuntimeRole::Web,
            false,
        )
        .is_ok());
        assert!(validate_runtime_reference(
            WORKER,
            ContainerBackendKind::Docker,
            RuntimeRole::All,
            false,
        )
        .is_err());
    }
}
