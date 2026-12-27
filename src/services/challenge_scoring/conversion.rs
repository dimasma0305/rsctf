use super::*;
use crate::app_state::SharedState;
use crate::models::data::game_challenge;
use crate::services::{ad, challenge_mutations, challenge_workloads, container, event_security};
use crate::utils::enums::{ChallengeBuildStatus, FlagSolveMode, NetworkMode};

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Conversion {
    flag_count: i64,
    assigned_flags: bool,
    attachment: bool,
    checker: bool,
    starter: bool,
    image: bool,
    runtime_count: i64,
    transition: bool,
    maintenance: bool,
}

pub(crate) async fn check_conversion(
    db: &mut PgConnection,
    st: &SharedState,
    c: &game_challenge::Model,
    target: ChallengeType,
) -> AppResult<Conversion> {
    if c.challenge_type == target {
        return Err(AppError::bad_request("Choose a different challenge type."));
    }
    if c.is_enabled {
        return Err(AppError::conflict(
            "Disable this challenge first so existing services can retire. Keep a scoring snapshot before switching formats.",
        ));
    }
    let engine = target.uses_ad_engine() || c.challenge_type.uses_ad_engine();
    let maintenance =
        engine && challenge_mutations::ad_epoch_scoring_started_locked(db, c.game_id).await?;
    if maintenance && !ad::maintenance::editing_allowed(db, c.game_id).await? {
        return Err(AppError::conflict(
            "Open Operations → Live challenge updates and wait for the maintenance window before changing a scored A&D or KotH type.",
        ));
    }
    let impact = sqlx::query_as::<_, Conversion>(
        r#"SELECT (SELECT count(*) FROM "FlagContexts" WHERE challenge_id=c.id) flag_count,
          EXISTS(SELECT 1 FROM "GameInstances" WHERE challenge_id=c.id AND flag_id IS NOT NULL)
            OR EXISTS(SELECT 1 FROM "FlagContexts" WHERE challenge_id=c.id AND is_occupied) assigned_flags,
          c.attachment_id IS NOT NULL attachment, c.ad_checker_image IS NOT NULL checker,
          EXISTS(SELECT 1 FROM "AdPatchStarters" WHERE challenge_id=c.id) starter,
          c.container_image IS NOT NULL image,
          (SELECT count(*) FROM "GameInstances" WHERE challenge_id=c.id AND container_id IS NOT NULL)
          + (SELECT count(*) FROM "AdTeamServices" WHERE challenge_id=c.id AND container_id IS NOT NULL)
          + (SELECT count(*) FROM "KothTargets" WHERE challenge_id=c.id AND container_id IS NOT NULL)
          + (c.shared_container_id IS NOT NULL)::int + (c.test_container_id IS NOT NULL)::int runtime_count,
          EXISTS(SELECT 1 FROM "ChallengeDefinitionTransitions" WHERE challenge_id=c.id)
          OR EXISTS(SELECT 1 FROM "CompetitionMaintenanceWindows" WHERE game_id=c.game_id AND state='Applying') transition,
          $3::boolean maintenance
          FROM "GameChallenges" c WHERE id=$1 AND game_id=$2"#,
    ).bind(c.id).bind(c.game_id).bind(maintenance)
     .fetch_one(&mut *db).await.map_err(database)?;
    if impact.transition
        || impact.runtime_count != 0
        || [c.build_status, c.variant_generator_build_status]
            .into_iter()
            .any(|status| {
                matches!(
                    status,
                    ChallengeBuildStatus::Building | ChallengeBuildStatus::Queued
                )
            })
    {
        return Err(AppError::conflict("Finish pending builds, maintenance and runtime cleanup, including test instances, before changing type."));
    }
    if target.is_static() && impact.assigned_flags {
        return Err(AppError::conflict("Allocated per-team flags cannot become shared answers. Use a separate static challenge."));
    }
    if target.is_dynamic() && c.flag_solve_mode != FlagSolveMode::Any {
        return Err(AppError::conflict(
            "Required static flag progress cannot be converted to dynamic scoring.",
        ));
    }
    if c.ad_self_hosted
        || c.ad_allow_egress
        || c.ad_ssh_requires_flag
        || c.ad_allow_own_flag_for_ssh_unlock
    {
        return Err(AppError::conflict("Turn off self-hosting, egress and SSH proof settings before converting this challenge."));
    }
    if c.enable_traffic_capture && !target.is_container() {
        return Err(AppError::conflict(
            "Turn off traffic capture before switching to an attachment.",
        ));
    }
    if target == ChallengeType::DynamicContainer {
        if let Some(template) = c.flag_template.as_deref() {
            crate::utils::flag_policy::validate_dynamic_template(template)
                .map_err(|error| AppError::bad_request(error.to_string()))?;
        }
    }
    if let Some(spec) = &c.workload_spec {
        challenge_workloads::validate_json_for_challenge(target, spec.clone())?;
    }
    container::validate_network_mode_value(target, c.network_mode.unwrap_or(NetworkMode::Open))?;
    container::profiles::policy::validate_selection(
        st,
        c.runtime_profile.as_deref(),
        target,
        false,
        c.workload_spec.is_some(),
        c.enable_traffic_capture,
    )?;
    event_security::validate_challenge_provenance_modes(
        target,
        c.variant_mode,
        c.solve_receipt_mode,
        c.receipt_verifier_identity.as_deref(),
        st.config.as_ref(),
    )?;
    Ok(impact)
}

pub(super) async fn convert(
    db: &mut PgConnection,
    scope: Scope,
    current: ChallengeType,
    target: ChallengeType,
) -> AppResult<()> {
    // No runtime is published here. Normal enable/build checks apply to the new draft.
    let updated = sqlx::query(
        r#"UPDATE "GameChallenges" SET "Type"=$4, revision=revision+1,
           ad_control_revision=ad_control_revision+1, enable_shared_container=false,
           ad_allow_self_reset=false
           WHERE game_id=$1 AND id=$2 AND "Type"=$3 AND NOT is_enabled AND NOT deletion_pending"#,
    )
    .bind(scope.game)
    .bind(scope.challenge)
    .bind(current as i16)
    .bind(target as i16)
    .execute(&mut *db)
    .await
    .map_err(database)?;
    if updated.rows_affected() != 1 {
        return Err(stale());
    }
    if current.uses_ad_engine() || target.uses_ad_engine() {
        sqlx::query(
            r#"UPDATE "CompetitionMaintenanceWindows"
              SET touched_challenge_ids=array_append(touched_challenge_ids,$2)
              WHERE game_id=$1 AND state='Editing' AND NOT ($2=ANY(touched_challenge_ids))"#,
        )
        .bind(scope.game)
        .bind(scope.challenge)
        .execute(db)
        .await
        .map_err(database)?;
    }
    Ok(())
}
