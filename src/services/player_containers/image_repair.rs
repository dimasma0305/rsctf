use super::eligibility::{
    authorize_on_demand_build, ineligible_container_start_error, player_request_is_eligible_now,
    ContainerRequestMode,
};
use super::*;
use crate::services::challenge_builds::repair;
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::enums::ChallengeBuildStatus;

static RUNTIME_IMAGE_BUILDS: std::sync::LazyLock<crate::utils::single_flight::SingleFlight<bool>> =
    std::sync::LazyLock::new(crate::utils::single_flight::SingleFlight::new);
const RUNTIME_IMAGE_REPAIR_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuntimeImageRepairPlan {
    BackendManaged,
    Ready,
    RebuildFromArchive,
    Unavailable,
}

fn runtime_image_repair_plan(
    immutable_image: &str,
    image_present: bool,
    archive_available: bool,
) -> RuntimeImageRepairPlan {
    if !crate::services::challenge_images::is_local_image_id(immutable_image) {
        return RuntimeImageRepairPlan::BackendManaged;
    }
    if image_present {
        return RuntimeImageRepairPlan::Ready;
    }
    if archive_available {
        RuntimeImageRepairPlan::RebuildFromArchive
    } else {
        RuntimeImageRepairPlan::Unavailable
    }
}

/// Build an eligible queued image on the first runtime demand. The detached
/// single-flight leader keeps building if the initiating HTTP request times
/// out, while the PostgreSQL image lock collapses leaders across replicas.
pub(crate) async fn prepare_queued_image(
    st: &SharedState,
    challenge: &game_challenge::Model,
) -> AppResult<bool> {
    if challenge.build_status != ChallengeBuildStatus::Queued {
        return Ok(false);
    }
    let policy = crate::services::container_policy::ContainerPolicy::load(st.pg()).await?;
    if !crate::services::image_storage::lazy_build_eligible(&policy, challenge) {
        return Ok(false);
    }
    let st = st.clone();
    let challenge = challenge.clone();
    let flight_key = format!("runtime-image-build:{}", challenge.id);
    let built = RUNTIME_IMAGE_BUILDS
        .run_with_timeout(
            &flight_key,
            RUNTIME_IMAGE_REPAIR_TIMEOUT,
            move || async move {
                let outcome =
                    crate::services::challenge_builds::ensure_challenge_image(&st, &challenge)
                        .await;
                let ready = repair::runtime_ready(&st, &challenge, &outcome).await;
                if ready {
                    tracing::info!(
                        game = challenge.game_id,
                        challenge = challenge.id,
                        "built challenge image on first runtime demand"
                    );
                } else {
                    tracing::error!(
                        game = challenge.game_id,
                        challenge = challenge.id,
                        "on-demand challenge image build failed"
                    );
                }
                ready
            },
        )
        .await;
    if built {
        Ok(true)
    } else {
        Err(AppError::unavailable(
            "The challenge image could not be built on demand. An administrator must inspect its build log.",
        ))
    }
}

/// Recover a daemon-local image that disappeared after a successful build.
/// Repository digests remain the backend's responsibility because Docker can
/// pull them without changing identity. A local ID is repaired only from the
/// persisted trusted archive; the mutable configured tag is never a fallback.
pub(crate) async fn repair_missing_legacy_image(
    st: &SharedState,
    challenge: &game_challenge::Model,
    immutable_image: &str,
) -> AppResult<bool> {
    if !crate::services::challenge_images::is_local_image_id(immutable_image) {
        return Ok(false);
    }
    let image_present = repair::available(st, challenge, immutable_image).await?;
    // A source-only attachment without a build selector is not a runtime
    // context. Never repair it by pulling a mutable configured tag.
    let archive_available = repair::has_build_context(challenge);
    match runtime_image_repair_plan(immutable_image, image_present, archive_available) {
        RuntimeImageRepairPlan::BackendManaged | RuntimeImageRepairPlan::Ready => Ok(false),
        RuntimeImageRepairPlan::Unavailable => Err(AppError::ChallengeAssetUnavailable {
            game_id: challenge.game_id,
            challenge_id: challenge.id,
        }),
        RuntimeImageRepairPlan::RebuildFromArchive => {
            repair::restore(st, challenge, repair::Origin::Demand).await?;
            Ok(true)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdmissionImagePlan<'a> {
    Ready,
    BuildQueued,
    RepairMissing(&'a str),
}

fn admission_image_plan(
    build_status: ChallengeBuildStatus,
    missing_local_image: Option<&str>,
) -> AdmissionImagePlan<'_> {
    if build_status == ChallengeBuildStatus::Queued {
        return AdmissionImagePlan::BuildQueued;
    }
    match missing_local_image {
        Some(image) => AdmissionImagePlan::RepairMissing(image),
        None => AdmissionImagePlan::Ready,
    }
}

/// Materialize a queued or pruned image before a player start is admitted.
/// `operations::spawn_owner` bounds an admitted launch to its deadline. A
/// multi-minute build inside that window timed out the owner and failed its
/// followers although the detached build kept running, so the player saw an
/// error and then an instant success on the next click. Both builders are
/// detached single flights: a cancelled waiter does not cancel them and a
/// retried request rejoins. The admitted launch still takes its own locked
/// definition snapshot, which remains the decisive recheck.
/// Return the fresh challenge after preparation publishes its image, so the
/// admission fence and shared/per-team scope use that same definition.
pub(crate) async fn prepare_image_before_admission(
    st: &SharedState,
    caller: LiveParticipationIdentity<'_>,
    challenge: game_challenge::Model,
) -> AppResult<game_challenge::Model> {
    let legacy_image = crate::services::challenge_workloads::resolve_runtime(st, &challenge)
        .ok()
        .and_then(|runtime| runtime.legacy_image);
    let mut missing_local_image = None;
    if let Some(image) = legacy_image.as_deref() {
        if crate::services::challenge_images::is_local_image_id(image)
            && !repair::available(st, &challenge, image).await?
        {
            missing_local_image = Some(image);
        }
    }
    let prepared = match admission_image_plan(challenge.build_status, missing_local_image) {
        AdmissionImagePlan::Ready => false,
        AdmissionImagePlan::BuildQueued => {
            // The first-build transition keeps its exact authorization gate. A
            // queued challenge that is not lazily buildable falls through to
            // the admitted launch's own error.
            if authorize_on_demand_build(st, caller, &challenge).await? {
                prepare_queued_image(st, &challenge).await?
            } else {
                false
            }
        }
        AdmissionImagePlan::RepairMissing(image) => {
            let mode = if uses_shared_container(&challenge) {
                ContainerRequestMode::Shared
            } else {
                ContainerRequestMode::PerTeam
            };
            if !player_request_is_eligible_now(st, caller, challenge.id, mode).await? {
                return Err(ineligible_container_start_error(st, &challenge));
            }
            repair_missing_legacy_image(st, &challenge, image).await?
        }
    };
    if prepared {
        return load_playable_challenge(st, challenge.game_id, challenge.id).await;
    }
    // An exposed legacy challenge without a usable build is an organizer issue.
    // Keep editor validation as 4xx and avoid claiming an operation or starting
    // an automatic retry loop. Aggregate workloads have their own image policy.
    if challenge.workload_spec.is_none()
        && (challenge.build_status != ChallengeBuildStatus::Success
            || challenge
                .build_image_digest
                .as_deref()
                .is_none_or(|id| id.trim().is_empty()))
    {
        let roster =
            crate::services::play_scope::lock_live_challenge(st.pg(), caller, challenge.id).await?;
        roster.release().await?;
        return Err(AppError::ChallengeAssetUnavailable {
            game_id: challenge.game_id,
            challenge_id: challenge.id,
        });
    }
    Ok(challenge)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PORTABLE: &str =
        "registry.example/ctf/app@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn present_local_image_needs_no_repair() {
        assert_eq!(
            runtime_image_repair_plan(LOCAL, true, true),
            RuntimeImageRepairPlan::Ready
        );
    }

    #[test]
    fn missing_local_image_repairs_only_from_trusted_archive() {
        assert_eq!(
            runtime_image_repair_plan(LOCAL, false, true),
            RuntimeImageRepairPlan::RebuildFromArchive
        );
        assert_eq!(
            runtime_image_repair_plan(LOCAL, false, false),
            RuntimeImageRepairPlan::Unavailable
        );
    }

    #[test]
    fn admission_plan_builds_queued_images_and_repairs_only_missing_local_ids() {
        assert_eq!(
            admission_image_plan(ChallengeBuildStatus::Queued, None),
            AdmissionImagePlan::BuildQueued
        );
        assert_eq!(
            admission_image_plan(ChallengeBuildStatus::Success, Some(LOCAL)),
            AdmissionImagePlan::RepairMissing(LOCAL)
        );
        assert_eq!(
            admission_image_plan(ChallengeBuildStatus::Success, None),
            AdmissionImagePlan::Ready
        );
    }

    #[test]
    fn player_create_prepares_its_image_before_the_bounded_operation_claim() {
        let source = include_str!("../../controllers/game/containers.rs");
        let start = source.find("pub async fn create_container").unwrap();
        let end = source.find("async fn perform_create_container").unwrap();
        let create = &source[start..end];
        let prepare = create
            .find("prepare_image_before_admission")
            .expect("player create must materialize or repair its image before admission");
        let admission = create
            .find("operations::admit_create(")
            .expect("player create must use the shared admission path");
        assert!(prepare < admission);
        let operations = include_str!("operations.rs");
        let (_, admit) = operations.split_once("async fn admit_create(").unwrap();
        let (admit, _) = admit.split_once("async fn claim_create(").unwrap();
        assert!(
            admit.contains("claim_create("),
            "admission must claim fresh launches"
        );
    }

    #[test]
    fn repository_digest_remains_backend_pull_owned() {
        assert_eq!(
            runtime_image_repair_plan(PORTABLE, false, false),
            RuntimeImageRepairPlan::BackendManaged
        );
    }
}
