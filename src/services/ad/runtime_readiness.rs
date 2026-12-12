//! Deployment-specific configuration errors, separate from transient launch failures.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::{
    app_state::SharedState, models::data::game_challenge,
    services::container::ContainerBackendKind, utils::enums::ChallengeType,
};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum RuntimeBlock {
    DockerEgressUnsupported,
    RuntimeProfileUnavailable,
}

impl RuntimeBlock {
    pub(crate) fn report(self, state: &SharedState, game: i32, challenge: i32) {
        let code = match self {
            Self::DockerEgressUnsupported => "DockerEgressUnsupported",
            Self::RuntimeProfileUnavailable => "RuntimeProfileUnavailable",
        };
        state
            .error_inbox
            .configuration_failure(code, game, challenge);
    }
}

fn classify(backend: Option<ContainerBackendKind>, egress: bool) -> Option<RuntimeBlock> {
    match backend {
        None => Some(RuntimeBlock::RuntimeProfileUnavailable),
        Some(ContainerBackendKind::Docker) if egress => Some(RuntimeBlock::DockerEgressUnsupported),
        _ => None,
    }
}

pub(crate) fn managed_block(
    state: &SharedState,
    profile: Option<&str>,
    egress: bool,
) -> Option<RuntimeBlock> {
    classify(state.containers.profile_backend_kind(profile).ok(), egress)
}

pub(crate) fn challenge_block(
    state: &SharedState,
    c: &game_challenge::Model,
) -> Option<RuntimeBlock> {
    if !c.challenge_type.uses_ad_engine()
        || (c.challenge_type == ChallengeType::AttackDefense && c.ad_self_hosted)
        || c.container_image
            .as_deref()
            .is_none_or(|image| image.trim().is_empty())
        || crate::services::challenge_images::remote_team_challenge(state, c)
    {
        return None;
    }
    managed_block(state, c.runtime_profile.as_deref(), c.ad_allow_egress)
}

#[test]
fn selected_backend_controls_competitive_egress() {
    use ContainerBackendKind::{Docker, Kubernetes};
    assert_eq!(
        classify(Some(Docker), true),
        Some(RuntimeBlock::DockerEgressUnsupported)
    );
    assert_eq!(classify(Some(Docker), false), None);
    assert_eq!(classify(Some(Kubernetes), true), None);
    assert_eq!(
        classify(None, false),
        Some(RuntimeBlock::RuntimeProfileUnavailable)
    );
}
