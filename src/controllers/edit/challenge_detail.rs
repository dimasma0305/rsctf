//! Organizer challenge detail projection.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

impl ChallengeEditDetailModel {
    pub(super) async fn from_challenge(
        st: &SharedState,
        c: &game_challenge::Model,
        flags: Vec<FlagInfoModel>,
    ) -> AppResult<Self> {
        // Load the linked attachment so the UI shows it after an upload — RSCTF
        // returns the attachment + its derived fileName from this endpoint.
        let (attachment, attach_name) = load_challenge_attachment(st, c.attachment_id).await;
        // Re-surface a live test container so the edit UI keeps showing it across
        // reloads (the client sets `testContainer` on create, then re-reads it
        // here). Was hardcoded None, so a refresh dropped the running container.
        let test_container = match c.test_container_id {
            Some(cid) => container::Entity::find_by_id(cid)
                .one(&st.db)
                .await
                .ok()
                .flatten()
                .and_then(|cont| serde_json::to_value(ContainerInfoModel::from(&cont)).ok()),
            None => None,
        };
        let workload_identity = crate::services::challenge_workloads::from_challenge(c)?
            .map(|spec| crate::services::challenge_workloads::workload_identity(&spec))
            .transpose()?;
        let storage_quota_enforced = st
            .containers
            .profile_storage_quota_enforced(c.runtime_profile.as_deref())
            .await;
        Ok(Self {
            id: c.id,
            revision: c.revision,
            title: c.title.clone(),
            content: c.content.clone(),
            category: c.category,
            challenge_type: c.challenge_type,
            hints: c.hints.clone(),
            released_hint_count: c.released_hint_count,
            flag_template: c.flag_template.clone(),
            is_enabled: c.is_enabled,
            deadline_utc: c.deadline_utc,
            submission_limit: c.submission_limit,
            accepted_count: c.accepted_count,
            effective_solve_count: if c.flag_solve_mode
                == crate::utils::enums::FlagSolveMode::Required
            {
                crate::services::static_flags::effective_counts(
                    st.pg(),
                    &[crate::services::static_flags::GameId(c.game_id)],
                    false,
                )
                .await?
                .get(&c.id)
                .map_or(0.0, |counts| counts.0)
            } else {
                f64::from(c.accepted_count)
            },
            container_image: c.container_image.clone(),
            memory_limit: c.memory_limit,
            storage_limit: c.storage_limit,
            storage_quota_enforced,
            cpu_count: c.cpu_count,
            expose_port: c.expose_port,
            workload_spec: c.workload_spec.clone(),
            runtime_profile: c.runtime_profile.clone(),
            runtime_profiles: st.containers.runtime_profiles(),
            runtime_transition_pending: false,
            workload_identity,
            file_name: attach_name.or_else(|| c.file_name.clone()),
            original_score: c.original_score,
            min_score_rate: c.min_score_rate,
            difficulty: c.difficulty,
            score_curve: c.score_curve,
            flag_solve_mode: c.flag_solve_mode,
            enable_traffic_capture: c.enable_traffic_capture,
            enable_shared_container: c.enable_shared_container,
            disable_blood_bonus: c.disable_blood_bonus,
            network_mode: c.network_mode,
            attachment,
            test_container,
            build_status: c.build_status,
            last_build_log: c.last_build_log.clone(),
            ad_checker_image: c.ad_checker_image.clone(),
            ad_allow_egress: c.ad_allow_egress,
            ad_allow_self_reset: c.ad_allow_self_reset,
            ad_ssh_requires_flag: c.ad_ssh_requires_flag,
            ad_allow_own_flag_for_ssh_unlock: c.ad_allow_own_flag_for_ssh_unlock,
            ad_self_hosted: c.ad_self_hosted,
            ad_scoring_weight: c.ad_scoring_weight,
            variant_mode: c.variant_mode,
            variant_generator_image: (c.variant_generator_build_context_subdir.is_none())
                .then(|| c.variant_generator_image.clone())
                .flatten(),
            variant_generator_digest: (c.variant_generator_build_context_subdir.is_none())
                .then(|| c.variant_generator_digest.clone())
                .flatten(),
            variant_generator_managed: c.variant_generator_build_context_subdir.as_deref()
                == Some(crate::services::git_sync::GENERATOR_CONTEXT_SUBDIR),
            variant_generator_resolved_digest: c
                .variant_generator_build_context_subdir
                .is_some()
                .then(|| c.variant_generator_digest.clone())
                .flatten(),
            variant_generator_build_status: c.variant_generator_build_status,
            variant_generator_last_build_log: c.variant_generator_last_build_log.clone(),
            solve_receipt_mode: c.solve_receipt_mode,
            receipt_verifier_identity: c.receipt_verifier_identity.clone(),
            flags,
        })
    }
}
