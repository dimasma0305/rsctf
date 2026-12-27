//! Conservative equivalence checks for repository updates to enabled runtimes.

use std::path::Path;

use crate::app_state::SharedState;
use crate::models::data::game_challenge;
use crate::utils::enums::{ChallengeType, NetworkMode};
use crate::utils::error::{AppError, AppResult};

use super::package::{archived_context_fingerprint, context_fingerprint};

pub(super) struct LiveRuntimeIntent<'a> {
    pub runtime_profile: Option<&'a str>,
    pub container_image: Option<&'a str>,
    pub declared_container_image: Option<&'a str>,
    pub memory_limit: Option<i32>,
    pub storage_limit: Option<i32>,
    pub cpu_count: Option<i32>,
    pub expose_port: Option<i32>,
    pub flag_template: Option<&'a str>,
    pub build_context_subdir: Option<&'a str>,
    pub local_build_context: Option<&'a Path>,
    pub checker_source: Option<&'a Path>,
    pub static_flags: &'a [String],
    pub enable_traffic_capture: bool,
    pub enable_shared_container: bool,
    pub network_mode: Option<NetworkMode>,
    pub ad_allow_egress: bool,
    pub ad_allow_self_reset: bool,
    pub ad_ssh_requires_flag: bool,
    pub ad_allow_own_flag_for_ssh_unlock: bool,
    pub ad_self_hosted: bool,
}

fn mutable_registry_reference_is_unverifiable(reference: Option<&str>) -> bool {
    reference.is_some_and(|reference| {
        !reference.contains("{{")
            && !crate::services::challenge_images::is_repository_digest(reference)
    })
}

async fn local_build_source_matches(
    st: &SharedState,
    challenge: &game_challenge::Model,
    intent: &LiveRuntimeIntent<'_>,
) -> bool {
    match intent.local_build_context {
        Some(current)
            if challenge.build_context_subdir.as_deref() == intent.build_context_subdir =>
        {
            let Some(hash) = challenge.original_archive_blob_path.as_deref() else {
                return false;
            };
            let archive = match st.source_archives.load(hash).await {
                Ok(archive) => archive,
                Err(_) => {
                    tracing::warn!(
                        challenge = challenge.id,
                        "git_sync: live build source could not be fingerprinted"
                    );
                    return false;
                }
            };
            let current = context_fingerprint(current).await;
            let retained =
                archived_context_fingerprint(archive, intent.build_context_subdir.unwrap_or("."))
                    .await;
            matches!((current, retained), (Ok(left), Ok(right)) if left == right)
        }
        None => challenge.build_context_subdir.is_none(),
        Some(_) => false,
    }
}

pub(super) async fn checker_source_matches(
    challenge: &game_challenge::Model,
    current: Option<&Path>,
) -> bool {
    match (current, challenge.ad_checker_image.as_deref()) {
        (Some(current), Some(retained)) => {
            let current = context_fingerprint(current).await;
            let retained = context_fingerprint(&Path::new(retained).join("src")).await;
            matches!((current, retained), (Ok(left), Ok(right)) if left == right)
        }
        (None, None) => true,
        _ => false,
    }
}

pub(super) async fn checker_healthy(
    existing: Option<&game_challenge::Model>,
    source: Option<&Path>,
) -> AppResult<bool> {
    match (existing.and_then(|c| c.ad_checker_image.as_deref()), source) {
        (Some(path), Some(source)) => {
            super::checker::matches_requested_environment(Path::new(path), source).await
        }
        (None, None) => Ok(true),
        _ => Ok(false),
    }
}

async fn static_flag_policy_matches(
    st: &SharedState,
    challenge: &game_challenge::Model,
    requested: &[String],
) -> AppResult<bool> {
    if challenge.challenge_type != ChallengeType::StaticContainer {
        return Ok(true);
    }
    let mut stored = sqlx::query_scalar::<_, String>(
        r#"SELECT flag FROM "FlagContexts" WHERE challenge_id = $1 ORDER BY flag"#,
    )
    .bind(challenge.id)
    .fetch_all(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    stored.sort();
    stored.dedup();
    Ok(stored == requested)
}

#[derive(Default)]
pub(super) struct Comparison {
    pub settings_changed: bool,
    pub static_flags_changed: bool,
    pub image_matches: bool,
    pub source_matches: bool,
    pub checker_matches: bool,
}

pub(super) async fn compare(
    st: &SharedState,
    challenge: &game_challenge::Model,
    intent: &LiveRuntimeIntent<'_>,
) -> AppResult<Comparison> {
    let local_source_matches = local_build_source_matches(st, challenge, intent).await;
    let checker_matches = checker_source_matches(challenge, intent.checker_source).await;
    let flag_policy_matches =
        static_flag_policy_matches(st, challenge, intent.static_flags).await?;
    let image_matches = challenge.container_image.as_deref() == intent.container_image
        && challenge.build_context_subdir.as_deref() == intent.build_context_subdir
        && local_source_matches
        && !mutable_registry_reference_is_unverifiable(intent.declared_container_image);
    let settings_changed = challenge.container_image.as_deref() != intent.container_image
        || challenge.runtime_profile.as_deref() != intent.runtime_profile
        || challenge.memory_limit != intent.memory_limit
        || challenge.storage_limit != intent.storage_limit
        || challenge.cpu_count != intent.cpu_count
        || challenge.expose_port != intent.expose_port
        || challenge.flag_template.as_deref() != intent.flag_template
        || challenge.build_context_subdir.as_deref() != intent.build_context_subdir
        || challenge.enable_traffic_capture != intent.enable_traffic_capture
        || challenge.enable_shared_container != intent.enable_shared_container
        || challenge.network_mode != intent.network_mode
        || challenge.ad_allow_egress != intent.ad_allow_egress
        || challenge.ad_allow_self_reset != intent.ad_allow_self_reset
        || challenge.ad_ssh_requires_flag != intent.ad_ssh_requires_flag
        || challenge.ad_allow_own_flag_for_ssh_unlock != intent.ad_allow_own_flag_for_ssh_unlock
        || challenge.ad_self_hosted != intent.ad_self_hosted
        || !checker_matches
        || !flag_policy_matches;
    Ok(Comparison {
        settings_changed,
        static_flags_changed: !flag_policy_matches,
        image_matches,
        source_matches: local_source_matches,
        checker_matches,
    })
}

pub(super) fn selected_profile(
    st: &SharedState,
    container: Option<&super::manifest::ContainerSection>,
    existing: Option<&game_challenge::Model>,
    kind: ChallengeType,
    byoc: bool,
    capture: bool,
) -> AppResult<Option<String>> {
    let profile = container
        .and_then(|c| c.runtime_profile.as_ref())
        .cloned()
        .unwrap_or_else(|| existing.and_then(|c| c.runtime_profile.clone()));
    crate::services::container::profiles::policy::validate_selection(
        st,
        profile.as_deref(),
        kind,
        byoc,
        existing.is_some_and(|c| c.workload_spec.is_some()),
        capture,
    )?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutable_registry_tags_are_never_assumed_equivalent() {
        assert!(mutable_registry_reference_is_unverifiable(Some(
            "registry.example/team/service:stable"
        )));
        assert!(!mutable_registry_reference_is_unverifiable(Some(&format!(
            "registry.example/team/service@sha256:{}",
            "a".repeat(64)
        ))));
        assert!(!mutable_registry_reference_is_unverifiable(Some(
            "{{.slug}}:latest"
        )));
        assert!(!mutable_registry_reference_is_unverifiable(None));
    }
}
