use sea_orm::ActiveValue::Set;

use super::{
    apply_ad_creation_settings, apply_clone_challenge_defaults, validate_schedule_transition,
    validate_scoring_transition, GameInfoModel,
};

#[test]
fn new_events_default_to_unlisted_and_edits_preserve_visibility_when_omitted() {
    use crate::services::game_config::new_event_hidden;

    let mut current = super::update_support::tests::event_fixture();
    let omitted: GameInfoModel = serde_json::from_value(serde_json::json!({})).unwrap();
    assert!(new_event_hidden(omitted.hidden));
    let stored = serde_json::to_value(&omitted).unwrap();
    assert!(stored.get("hidden").is_none());
    assert!(stored.get("bloodBonus").is_none());
    let replayed: GameInfoModel = serde_json::from_value(stored).unwrap();
    assert_eq!(replayed.hidden, None);
    assert_eq!(replayed.blood_bonus_value, None);
    assert!(serde_json::from_value::<GameInfoModel>(serde_json::json!({"hidden": null})).is_err());
    for hidden in [false, true] {
        current.hidden = hidden;
        let retained = super::update_support::requested_game(&current, &omitted, None);
        assert_eq!(retained.hidden, hidden);
        let explicit: GameInfoModel =
            serde_json::from_value(serde_json::json!({"hidden": !hidden})).unwrap();
        assert_eq!(new_event_hidden(explicit.hidden), !hidden);
        let changed = super::update_support::requested_game(&current, &explicit, None);
        assert_eq!(changed.hidden, !hidden);
        let response = serde_json::to_value(GameInfoModel::from_game(&changed)).unwrap();
        assert_eq!(response["hidden"], !hidden);
        let replayed: GameInfoModel = serde_json::from_value(response).unwrap();
        assert_eq!(replayed.hidden, Some(!hidden));
    }
}

#[test]
fn new_events_are_solo_and_edits_preserve_the_configured_team_size() {
    let mut current = super::update_support::tests::event_fixture();
    current.team_member_count_limit = 6;
    let omitted: GameInfoModel = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(omitted.configuration().team_member_count_limit, 1);
    let unchanged = super::update_support::requested_game(&current, &omitted, None);
    assert_eq!(unchanged.team_member_count_limit, 6);
    for limit in [0, 1, 4, 100] {
        let model: GameInfoModel = serde_json::from_value(serde_json::json!({
            "teamMemberCountLimit": limit
        }))
        .unwrap();
        assert_eq!(model.configuration().team_member_count_limit, limit);
        let changed = super::update_support::requested_game(&current, &model, None);
        assert_eq!(changed.team_member_count_limit, limit);
        assert_eq!(
            GameInfoModel::from_game(&changed).team_member_count_limit,
            Some(limit)
        );
    }
}

#[test]
fn game_creation_keeps_every_supplied_ad_timing_field() {
    let model: GameInfoModel = serde_json::from_value(serde_json::json!({
        "adWarmupSeconds": 0,
        "adSnapshotRetentionDays": 9,
        "adTickSeconds": 30,
        "adFlagLifetimeTicks": 5,
        "adResetCooldownMinutes": 7,
        "adAllowSnapshotDownload": false,
        "adGetflagWindowFraction": 0.9,
        "adMinGracePeriodSeconds": 1,
        "adEpochTicks": 2
    }))
    .unwrap();
    let mut active = crate::models::data::game::ActiveModel::default();
    apply_ad_creation_settings(&model, &mut active);

    assert_eq!(active.ad_warmup_seconds, Set(Some(0)));
    assert_eq!(active.ad_snapshot_retention_days, Set(Some(9)));
    assert_eq!(active.ad_tick_seconds, Set(Some(30)));
    assert_eq!(active.ad_flag_lifetime_ticks, Set(Some(5)));
    assert_eq!(active.ad_reset_cooldown_minutes, Set(Some(7)));
    assert_eq!(active.ad_allow_snapshot_download, Set(false));
    assert_eq!(active.ad_getflag_window_fraction, Set(Some(0.9)));
    assert_eq!(active.ad_min_grace_period_seconds, Set(Some(1)));
    assert_eq!(active.ad_epoch_ticks, Set(2));
}

#[test]
fn game_info_server_time_is_response_owned_and_uses_unix_milliseconds() {
    let now = chrono::Utc::now();
    let mut model: GameInfoModel = serde_json::from_value(serde_json::json!({
        "serverTime": now.timestamp_millis()
    }))
    .unwrap();

    assert_eq!(model.server_time, None);
    model.server_time = Some(now);
    let serialized = serde_json::to_value(model).unwrap();
    assert_eq!(serialized["serverTime"], now.timestamp_millis());
}

#[test]
fn game_delete_stamps_server_time_after_delayed_teardown() {
    let source = include_str!("games/deletion_handlers.rs");
    let delete_start = source
        .find("pub async fn delete_game(")
        .expect("delete_game controller exists");
    let delete = &source[delete_start..];
    let final_teardown = delete
        .rfind("flush_game_scoreboards(&st, id).await;")
        .expect("delete_game completes its final cache teardown");
    let response_stamp = delete
        .rfind("GameInfoModel::from_game(&g)")
        .expect("delete_game stamps its response model");

    assert!(
        response_stamp > final_teardown,
        "delete_game captured serverTime before its slow teardown completed"
    );
}

#[test]
fn clone_challenge_defaults_match_non_nullable_schema_defaults() {
    use crate::models::data::game_challenge;
    use crate::utils::enums::{
        ChallengeBuildStatus, ChallengeVariantMode, NetworkMode, ScoreCurve,
    };

    let mut active = game_challenge::ActiveModel {
        variant_mode: Set(ChallengeVariantMode::PerParticipation),
        variant_generator_build_context_subdir: Set(Some("generator".to_string())),
        variant_generator_build_status: Set(ChallengeBuildStatus::Failed),
        variant_generator_last_build_log: Set(Some("failed".to_string())),
        ..Default::default()
    };
    apply_clone_challenge_defaults(&mut active);

    assert_eq!(active.enable_shared_container, Set(false));
    assert_eq!(active.score_curve, Set(ScoreCurve::Standard));
    assert_eq!(active.network_mode, Set(Some(NetworkMode::Open)));
    assert_eq!(active.ad_allow_egress, Set(false));
    assert_eq!(active.ad_allow_self_reset, Set(false));
    assert_eq!(active.ad_ssh_requires_flag, Set(false));
    assert_eq!(active.ad_self_hosted, Set(false));
    assert_eq!(active.variant_mode, Set(ChallengeVariantMode::Disabled));
    assert_eq!(active.variant_generator_image, Set(None));
    assert_eq!(active.variant_generator_digest, Set(None));
    assert_eq!(active.variant_generator_build_context_subdir, Set(None));
    assert_eq!(
        active.variant_generator_build_status,
        Set(ChallengeBuildStatus::None)
    );
    assert_eq!(active.variant_generator_last_build_log, Set(None));
}

#[test]
fn unstarted_template_scoring_shape_remains_mutable() {
    assert!(validate_scoring_transition(
        8,
        None,
        Some(5),
        Some(120),
        Some(0.5),
        Some(3),
        None,
        4,
        Some(6),
        Some(60),
        Some(0.25),
        Some(1),
    )
    .is_ok());
}

#[test]
fn started_epoch_shape_is_immutable() {
    let validate = |epoch_ticks, lifetime, tick_seconds, window_fraction, grace_seconds| {
        validate_scoring_transition(
            8,
            Some(9),
            Some(5),
            Some(120),
            Some(0.5),
            Some(3),
            Some(9),
            epoch_ticks,
            Some(lifetime),
            Some(tick_seconds),
            Some(window_fraction),
            Some(grace_seconds),
        )
    };
    assert!(validate(4, 5, 120, 0.5, 3).is_err());
    assert!(validate(8, 6, 120, 0.5, 3).is_err());
    assert!(validate(8, 5, 60, 0.5, 3).is_err());
    assert!(validate(8, 5, 120, 0.25, 3).is_err());
    assert!(validate(8, 5, 120, 0.5, 2).is_err());
    assert!(validate(8, 5, 120, 0.5, 3).is_ok());
    assert!(validate_scoring_transition(
        8,
        Some(9),
        Some(5),
        Some(120),
        Some(0.5),
        Some(3),
        None,
        8,
        None,
        Some(120),
        Some(0.5),
        Some(3),
    )
    .is_err());
}

#[test]
fn koth_only_boundary_leaves_ad_epoch_mutable_but_locks_shared_timing() {
    let validate = |epoch_ticks, tick_seconds, window_fraction, grace_seconds| {
        validate_scoring_transition(
            8,
            None,
            Some(5),
            Some(120),
            Some(window_fraction),
            Some(grace_seconds),
            Some(9),
            epoch_ticks,
            Some(5),
            Some(tick_seconds),
            Some(0.5),
            Some(3),
        )
    };
    assert!(validate(4, 120, 0.5, 3).is_ok());
    assert!(validate(8, 60, 0.5, 3).is_err());
    assert!(validate(8, 120, 0.25, 3).is_err());
    assert!(validate(8, 120, 0.5, 1).is_err());
    assert!(validate(8, 120, 0.5, 3).is_ok());
}

#[test]
fn ad_only_game_does_not_require_a_koth_compatible_epoch() {
    assert!(validate_scoring_transition(
        4,
        Some(9),
        Some(5),
        Some(120),
        Some(0.5),
        Some(3),
        None,
        4,
        Some(5),
        Some(120),
        Some(0.5),
        Some(3),
    )
    .is_ok());
}

#[test]
fn game_info_rejects_out_of_range_epoch_timing() {
    let start = chrono::Utc::now().timestamp_millis();
    for mut value in [
        serde_json::json!({ "adEpochTicks": 0 }),
        serde_json::json!({ "adEpochTicks": 65 }),
        serde_json::json!({ "adTickSeconds": 29 }),
        serde_json::json!({ "adFlagLifetimeTicks": 0 }),
        serde_json::json!({ "adGetflagWindowFraction": 0.01 }),
        serde_json::json!({ "adMinGracePeriodSeconds": 0 }),
        serde_json::json!({ "adResetCooldownMinutes": -1 }),
        serde_json::json!({ "adSnapshotRetentionDays": 0 }),
        serde_json::json!({ "teamMemberCountLimit": -1 }),
        serde_json::json!({ "containerCountLimit": -1 }),
        serde_json::json!({ "kothEpochTicks": 1 }),
        serde_json::json!({ "kothCycleTicks": 0 }),
        serde_json::json!({ "kothChampionCooldownTicks": 64 }),
        serde_json::json!({ "kothClaimConfirmationTicks": 0 }),
    ] {
        value["start"] = serde_json::json!(start);
        value["end"] = serde_json::json!(start + 60_000);
        let model: GameInfoModel = serde_json::from_value(value).unwrap();
        assert!(model.validate().is_err());
    }

    let mut model: GameInfoModel = serde_json::from_value(serde_json::json!({
        "start": start,
        "end": start + 60_000,
        "adEpochTicks": 64,
        "adTickSeconds": 600,
        "adFlagLifetimeTicks": 50,
        "adGetflagWindowFraction": 0.9,
        "adMinGracePeriodSeconds": 60
    }))
    .unwrap();
    assert!(model.validate().is_ok());
    model.ad_getflag_window_fraction = Some(f64::NAN);
    assert!(model.validate().is_err());
}

#[test]
fn game_window_requires_positive_duration_and_idle_started_event_is_reschedulable() {
    let start = chrono::Utc::now();
    let mut model: GameInfoModel = serde_json::from_value(serde_json::json!({
        "start": start.timestamp_millis(),
        "end": start.timestamp_millis()
    }))
    .unwrap();
    assert!(model.validate().is_err());
    model.end_time_utc = start + chrono::Duration::seconds(1);
    assert!(model.validate().is_ok());

    let later_start = start + chrono::Duration::hours(1);
    let later_end = start + chrono::Duration::hours(2);
    assert!(validate_schedule_transition(
        start,
        later_start,
        later_start,
        later_end,
        false,
        false,
        false,
    )
    .is_ok());
}

#[test]
fn schedule_preserves_recorded_activity_but_allows_end_extension() {
    let start = chrono::Utc::now();
    let end = start + chrono::Duration::hours(1);

    assert!(validate_schedule_transition(
        start,
        end,
        start + chrono::Duration::minutes(1),
        end,
        true,
        false,
        false,
    )
    .is_err());
    assert!(validate_schedule_transition(
        start,
        end,
        start,
        end - chrono::Duration::minutes(1),
        true,
        false,
        false,
    )
    .is_ok());
    assert!(validate_schedule_transition(
        start,
        end,
        start,
        end + chrono::Duration::minutes(1),
        true,
        false,
        false,
    )
    .is_ok());
}

#[test]
fn finalized_schedule_can_extend_but_koth_snapshot_preserves_its_start() {
    let start = chrono::Utc::now();
    let end = start + chrono::Duration::hours(1);
    assert!(validate_schedule_transition(
        start,
        end,
        start,
        end + chrono::Duration::minutes(1),
        false,
        true,
        false,
    )
    .is_ok());
    assert!(validate_schedule_transition(
        start,
        end,
        start,
        end + chrono::Duration::minutes(1),
        true,
        false,
        true,
    )
    .is_ok());
    assert!(validate_schedule_transition(
        start,
        end,
        start + chrono::Duration::minutes(1),
        end + chrono::Duration::minutes(1),
        true,
        false,
        true,
    )
    .is_err());
    assert!(validate_schedule_transition(
        start,
        end,
        start,
        end - chrono::Duration::minutes(1),
        true,
        false,
        true,
    )
    .is_err());
}

#[test]
fn schedule_cannot_retroactively_exclude_recorded_activity() {
    let now = chrono::Utc::now();
    assert!(validate_schedule_transition(
        now - chrono::Duration::hours(2),
        now + chrono::Duration::hours(1),
        now - chrono::Duration::hours(2),
        now - chrono::Duration::minutes(1),
        true,
        false,
        false,
    )
    .is_err());
    assert!(validate_schedule_transition(
        now - chrono::Duration::hours(2),
        now - chrono::Duration::hours(1),
        now - chrono::Duration::hours(2),
        now + chrono::Duration::hours(1),
        true,
        true,
        false,
    )
    .is_ok());
}
