//! Atomic persistence and deployment-local sanitization for game archives.

use std::collections::{BTreeMap, BTreeSet};

use sea_orm::DatabaseTransaction;

use super::*;

/// Identifiers created by one definition import, for callers that restore
/// dependent rows inside the same transaction.
pub(in crate::controllers::edit) struct ImportedDefinition {
    pub(in crate::controllers::edit) game_id: i32,
    pub(in crate::controllers::edit) private_key: String,
    /// Source challenge id -> imported challenge id.
    pub(in crate::controllers::edit) challenge_ids: BTreeMap<i32, i32>,
    /// Imported division ids in the archive's `divisions` order.
    pub(in crate::controllers::edit) division_ids: Vec<i32>,
}

/// A transaction-scoped continuation that runs after the definition rows exist
/// and before the import commits.
pub(in crate::controllers::edit) type DefinitionContinuation<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<T>> + Send + 'a>>;

pub(super) async fn persist_game_import(
    st: &SharedState,
    entries: &BTreeMap<String, Vec<u8>>,
    export_game: &ExportGameModel,
    export_challenges: &[ExportChallengeModel],
) -> AppResult<i32> {
    let (definition, ()) =
        persist_game_import_with(st, entries, export_game, export_challenges, |_, _| {
            Box::pin(async { Ok(()) })
        })
        .await?;
    Ok(definition.game_id)
}

/// Persist a definition and run `continuation` on the same transaction. The
/// whole import commits or rolls back as one unit; staged blobs are published
/// only on commit.
pub(in crate::controllers::edit) async fn persist_game_import_with<T, F>(
    st: &SharedState,
    entries: &BTreeMap<String, Vec<u8>>,
    export_game: &ExportGameModel,
    export_challenges: &[ExportChallengeModel],
    continuation: F,
) -> AppResult<(ImportedDefinition, T)>
where
    F: for<'a> FnOnce(
        &'a DatabaseTransaction,
        &'a ImportedDefinition,
    ) -> DefinitionContinuation<'a, T>,
{
    // Reject invalid domain data before writing any immutable bytes. The same
    // checks remain in the transaction as the authoritative publication gate.
    for challenge in export_challenges {
        crate::services::ad::ssh::own_flag::validate_policy(
            challenge.challenge_type,
            challenge.ad_self_hosted,
            challenge.ad_ssh_requires_flag,
            challenge.ad_allow_own_flag_for_ssh_unlock,
        )?;
        crate::services::container::profiles::policy::validate_selection(
            st,
            challenge.runtime_profile.as_deref(),
            challenge.challenge_type,
            challenge.ad_self_hosted,
            challenge.workload_spec.is_some(),
            challenge.enable_traffic_capture,
        )?;
        if let Some(storage_limit) = challenge.storage_limit {
            crate::services::container::validate_storage_limit_value(storage_limit)?;
        }
        if let Some(workload_spec) = challenge.workload_spec.clone() {
            crate::services::challenge_workloads::validate_json_for_challenge(
                challenge.challenge_type,
                workload_spec,
            )?;
        }
    }
    let prepared_attachments = prepare_import_attachments(st, entries, export_challenges).await?;
    let published_hashes = prepared_attachments
        .iter()
        .filter_map(|attachment| match attachment {
            PreparedImportAttachment::Local(stage) => Some(stage.blob.hash.clone()),
            PreparedImportAttachment::None | PreparedImportAttachment::Remote(_) => None,
        })
        .collect::<BTreeSet<_>>();
    let mut prepared_attachments = prepared_attachments.into_iter();
    let transaction = crate::utils::database::begin_seaorm_transaction(&st.db).await?;
    let result = persist_game_import_locked(
        &transaction,
        export_game,
        export_challenges,
        &mut prepared_attachments,
    )
    .await;

    let result = match result {
        Ok(definition) => match continuation(&transaction, &definition).await {
            Ok(extra) => Ok((definition, extra)),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    match result {
        Ok(imported) => {
            if prepared_attachments.next().is_some() {
                let _ = transaction.rollback().await;
                return Err(AppError::internal(
                    "game import attachment manifest was not fully consumed",
                ));
            }
            transaction.commit().await?;
            for hash in published_hashes {
                crate::controllers::assets::invalidate_asset_gate(st, &hash).await;
            }
            Ok(imported)
        }
        Err(error) => {
            if let Err(rollback_error) = transaction.rollback().await {
                tracing::error!(%rollback_error, "game import transaction rollback failed");
            }
            Err(error)
        }
    }
}

async fn persist_game_import_locked(
    transaction: &DatabaseTransaction,
    export_game: &ExportGameModel,
    export_challenges: &[ExportChallengeModel],
    prepared_attachments: &mut std::vec::IntoIter<PreparedImportAttachment>,
) -> AppResult<ImportedDefinition> {
    let (public_key, private_key) = crate::utils::crypto_utils::generate_game_keypair();
    let new_game = imported_game_model(export_game, public_key, private_key.clone())
        .insert(transaction)
        .await?;
    let mut division_ids = Vec::with_capacity(export_game.divisions.len());
    let mut challenge_id_map = BTreeMap::new();

    for src in export_challenges {
        if src.challenge_type == ChallengeType::DynamicContainer {
            if let Some(template) = src
                .flag_template
                .as_deref()
                .filter(|template| !crate::utils::flag_policy::is_blank(template))
            {
                crate::utils::flag_policy::validate_dynamic_template(template)
                    .map_err(|error| AppError::bad_request(error.to_string()))?;
            }
        }
        for flag in &src.flags {
            crate::utils::flag_policy::validate_normal(&flag.flag)
                .map_err(|error| AppError::bad_request(error.to_string()))?;
        }
        if let Some(storage_limit) = src.storage_limit {
            crate::services::container::validate_storage_limit_value(storage_limit)?;
        }
        let challenge_attachment_id = import_attachment(
            transaction,
            prepared_attachments
                .next()
                .ok_or_else(|| AppError::internal("game import attachment manifest ended early"))?,
        )
        .await?;
        let workload_spec = match src.workload_spec.clone() {
            Some(value) => Some(crate::services::challenge_workloads::to_json(
                crate::services::challenge_workloads::validate_json_for_challenge(
                    src.challenge_type,
                    value,
                )?,
            )?),
            None => None,
        };
        let challenge =
            imported_challenge_model(src, new_game.id, challenge_attachment_id, workload_spec)
                .insert(transaction)
                .await?;
        challenge_id_map.insert(src.id, challenge.id);

        for flag in &src.flags {
            let attachment_id = import_attachment(
                transaction,
                prepared_attachments.next().ok_or_else(|| {
                    AppError::internal("game import attachment manifest ended early")
                })?,
            )
            .await?;
            flag_context::ActiveModel {
                flag: Set(flag.flag.clone()),
                is_occupied: Set(false),
                challenge_id: Set(Some(challenge.id)),
                attachment_id: Set(attachment_id),
                ..Default::default()
            }
            .insert(transaction)
            .await?;
        }
    }

    for source in &export_game.divisions {
        let imported = division::ActiveModel {
            game_id: Set(new_game.id),
            name: Set(source.name.clone()),
            invite_code: Set(source.invite_code.clone()),
            default_permissions: Set(source.default_permissions),
            ..Default::default()
        }
        .insert(transaction)
        .await?;
        division_ids.push(imported.id);

        for config in &source.challenge_configs {
            let Some(&challenge_id) = challenge_id_map.get(&config.challenge_id) else {
                continue;
            };
            division_challenge_config::ActiveModel {
                division_id: Set(imported.id),
                challenge_id: Set(challenge_id),
                permissions: Set(config.permissions),
            }
            .insert(transaction)
            .await?;
        }
    }

    Ok(ImportedDefinition {
        game_id: new_game.id,
        private_key,
        challenge_ids: challenge_id_map,
        division_ids,
    })
}

fn imported_game_model(
    source: &ExportGameModel,
    public_key: String,
    private_key: String,
) -> game::ActiveModel {
    game::ActiveModel {
        title: Set(source.title.clone()),
        public_key: Set(public_key),
        private_key: Set(private_key),
        hidden: Set(true),
        practice_mode: Set(false),
        summary: Set(source.summary.clone()),
        content: Set(source.content.clone()),
        accept_without_review: Set(source.accept_without_review),
        allow_user_submissions: Set(source.allow_user_submissions),
        writeup_required: Set(source.writeup_required),
        ai_chat_links_enabled: Set(source.ai_chat_links_enabled),
        ai_chat_links_required: Set(source.ai_chat_links_required),
        solver_uploads_enabled: Set(source.solver_uploads_enabled),
        invite_code: Set(None),
        team_member_count_limit: Set(source.team_member_count_limit),
        // Webhooks are deployment-local outbound credentials. Old archives may
        // still deserialize the field, but an import must never activate it.
        discord_webhook: Set(None),
        container_count_limit: Set(source.container_count_limit),
        start_time_utc: Set(source.start_time_utc),
        end_time_utc: Set(source.end_time_utc),
        writeup_deadline: Set(source.writeup_deadline),
        freeze_time_utc: Set(source.freeze_time_utc),
        writeup_note: Set(source.writeup_note.clone()),
        blood_bonus_value: Set(blood_bonus_from_value(source.blood_bonus_value)),
        overall_weights: Set(source.overall_weights),
        // Posters are direct hash owners rather than attachment rows. Archives
        // do not bundle/refcount them, so retaining this hash would create a
        // deployment-local dangling reference.
        poster_hash: Set(None),
        ad_warmup_seconds: Set(source.ad_warmup_seconds),
        ad_tick_seconds: Set(source.ad_tick_seconds),
        ad_flag_lifetime_ticks: Set(source.ad_flag_lifetime_ticks),
        ad_reset_cooldown_minutes: Set(source.ad_reset_cooldown_minutes),
        ad_getflag_window_fraction: Set(source.ad_getflag_window_fraction),
        ad_min_grace_period_seconds: Set(source.ad_min_grace_period_seconds),
        ad_allow_snapshot_download: Set(source.ad_allow_snapshot_download.unwrap_or(true)),
        ad_snapshot_retention_days: Set(source.ad_snapshot_retention_days),
        ad_epoch_ticks: Set(source.ad_epoch_ticks),
        koth_epoch_ticks: Set(source.koth_epoch_ticks),
        koth_cycle_ticks: Set(source.koth_cycle_ticks),
        koth_champion_cooldown_ticks: Set(source.koth_champion_cooldown_ticks),
        koth_claim_confirmation_ticks: Set(source.koth_claim_confirmation_ticks),
        ad_scoring_start_round: Set(None),
        ad_scoring_paused: Set(false),
        vpn_access_required: Set(source.vpn_access_required),
        vpn_behavior_telemetry_enabled: Set(source.vpn_behavior_telemetry_enabled),
        vpn_flag_scan_enabled: Set(source.vpn_flag_scan_enabled),
        vpn_provider_dns_telemetry_enabled: Set(source.vpn_provider_dns_telemetry_enabled),
        vpn_source_asn_telemetry_enabled: Set(source.vpn_source_asn_telemetry_enabled),
        vpn_device_sharing_telemetry_enabled: Set(source.vpn_device_sharing_telemetry_enabled),
        ..Default::default()
    }
}

fn imported_challenge_model(
    source: &ExportChallengeModel,
    game_id: i32,
    attachment_id: Option<i32>,
    workload_spec: Option<JsonValue>,
) -> game_challenge::ActiveModel {
    // A repository-built generator is a daemon-local executable plus an
    // unbundled source archive. Game exports cannot safely move either one to
    // another installation, so require the imported copy to be re-bound to a
    // repository (or configured with an explicit registry digest) first.
    let managed_generator = source.variant_generator_build_context_subdir.as_deref()
        == Some(crate::services::git_sync::GENERATOR_CONTEXT_SUBDIR);
    game_challenge::ActiveModel {
        game_id: Set(game_id),
        attachment_id: Set(attachment_id),
        title: Set(source.title.clone()),
        content: Set(source.content.clone()),
        category: Set(source.category),
        challenge_type: Set(source.challenge_type),
        hints: Set(source.hints.clone()),
        released_hint_count: Set(0),
        flag_template: Set(source
            .flag_template
            .clone()
            .filter(|template| !crate::utils::flag_policy::is_blank(template))),
        file_name: Set(source.file_name.clone()),
        container_image: Set(source.container_image.clone()),
        network_mode: Set(Some(source.network_mode.unwrap_or(NetworkMode::Open))),
        memory_limit: Set(source.memory_limit),
        storage_limit: Set(source.storage_limit),
        cpu_count: Set(source.cpu_count),
        expose_port: Set(source.expose_port),
        workload_spec: Set(workload_spec),
        runtime_profile: Set(source.runtime_profile.clone()),
        deadline_utc: Set(source.deadline_utc),
        enable_traffic_capture: Set(source.enable_traffic_capture),
        enable_shared_container: Set(source.challenge_type == ChallengeType::StaticContainer
            && source.enable_shared_container),
        disable_blood_bonus: Set(source.disable_blood_bonus),
        original_score: Set(source.original_score),
        min_score_rate: Set(source.min_score_rate),
        difficulty: Set(source.difficulty),
        score_curve: Set(source.score_curve),
        flag_solve_mode: Set(source.flag_solve_mode),
        submission_limit: Set(source.submission_limit),
        is_enabled: Set(false),
        accepted_count: Set(0),
        submission_count: Set(0),
        review_status: Set(ChallengeReviewStatus::Active),
        build_status: Set(ChallengeBuildStatus::None),
        // Checker paths/images are deployment-local executable references. An
        // imported template must be explicitly configured and rebuilt here.
        ad_checker_image: Set(None),
        ad_allow_egress: Set(source.ad_allow_egress),
        ad_allow_self_reset: Set(source.ad_allow_self_reset),
        ad_ssh_requires_flag: Set(source.ad_ssh_requires_flag),
        ad_allow_own_flag_for_ssh_unlock: Set(source.ad_allow_own_flag_for_ssh_unlock),
        ad_self_hosted: Set(source.ad_self_hosted),
        ad_scoring_weight: Set(source.ad_scoring_weight),
        variant_mode: Set(if managed_generator {
            ChallengeVariantMode::Disabled
        } else {
            source.variant_mode
        }),
        variant_generator_image: Set((!managed_generator)
            .then(|| source.variant_generator_image.clone())
            .flatten()),
        variant_generator_digest: Set((!managed_generator)
            .then(|| source.variant_generator_digest.clone())
            .flatten()),
        variant_generator_build_context_subdir: Set(None),
        variant_generator_build_status: Set(ChallengeBuildStatus::None),
        variant_generator_last_build_log: Set(None),
        solve_receipt_mode: Set(source.solve_receipt_mode),
        receipt_verifier_identity: Set(source.receipt_verifier_identity.clone()),
        ..Default::default()
    }
}

enum PreparedImportAttachment {
    None,
    Remote(String),
    Local(crate::services::blob_refs::StagedBlob),
}

async fn prepare_import_attachments(
    st: &SharedState,
    entries: &BTreeMap<String, Vec<u8>>,
    challenges: &[ExportChallengeModel],
) -> AppResult<Vec<PreparedImportAttachment>> {
    let mut prepared = Vec::new();
    for challenge in challenges {
        let ordinal = prepared.len();
        prepared.push(
            prepare_import_attachment(
                st,
                entries,
                challenge.attachment_type,
                challenge.attachment_file_hash.as_deref(),
                challenge.attachment_remote_url.as_deref(),
                challenge.attachment_file_name.as_deref(),
                ordinal,
            )
            .await?,
        );
        for flag in &challenge.flags {
            let ordinal = prepared.len();
            prepared.push(
                prepare_import_attachment(
                    st,
                    entries,
                    flag.attachment_type,
                    flag.file_hash.as_deref(),
                    flag.remote_url.as_deref(),
                    flag.file_name.as_deref(),
                    ordinal,
                )
                .await?,
            );
        }
    }
    Ok(prepared)
}

#[allow(clippy::too_many_arguments)]
async fn prepare_import_attachment(
    st: &SharedState,
    entries: &BTreeMap<String, Vec<u8>>,
    file_type: Option<FileType>,
    file_hash: Option<&str>,
    remote_url: Option<&str>,
    file_name: Option<&str>,
    ordinal: usize,
) -> AppResult<PreparedImportAttachment> {
    match file_type.unwrap_or(FileType::None) {
        FileType::None => Ok(PreparedImportAttachment::None),
        FileType::Remote => Ok(PreparedImportAttachment::Remote(
            validate_remote_attachment_url(remote_url.unwrap_or_default())?,
        )),
        FileType::Local => {
            let Some(hash) = file_hash.filter(|hash| !hash.is_empty()) else {
                return Ok(PreparedImportAttachment::None);
            };
            let Some(bytes) = valid_bundled_blob(entries, hash) else {
                // Never link an attachment to an unavailable deployment-local
                // blob merely because another database happens to know its hash.
                return Ok(PreparedImportAttachment::None);
            };
            let name = file_name.unwrap_or(hash);
            let stage = crate::services::blob_refs::stage_blob(
                st.pg(),
                st.storage.as_ref(),
                uuid::Uuid::new_v4(),
                &format!("game-import:{ordinal}"),
                None,
                name,
                bytes,
            )
            .await?;
            Ok(PreparedImportAttachment::Local(stage))
        }
    }
}

async fn import_attachment(
    transaction: &DatabaseTransaction,
    prepared: PreparedImportAttachment,
) -> AppResult<Option<i32>> {
    let (file_type, remote_url, local_file_id) = match prepared {
        PreparedImportAttachment::None => return Ok(None),
        PreparedImportAttachment::Remote(url) => (FileType::Remote, Some(url), None),
        PreparedImportAttachment::Local(stage) => {
            let file_id = crate::services::blob_refs::publish_staged_blob_in_seaorm_transaction(
                transaction,
                &stage,
            )
            .await?;
            (FileType::Local, None, Some(file_id))
        }
    };

    let attachment = attachment::ActiveModel {
        file_type: Set(file_type),
        remote_url: Set(remote_url),
        local_file_id: Set(local_file_id),
        ..Default::default()
    }
    .insert(transaction)
    .await?;
    Ok(Some(attachment.id))
}

fn valid_bundled_blob<'a>(entries: &'a BTreeMap<String, Vec<u8>>, hash: &str) -> Option<&'a [u8]> {
    entries
        .get(&format!("files/{hash}"))
        .filter(|bytes| crate::utils::codec::sha256_hex(bytes) == hash)
        .map(Vec::as_slice)
}

#[cfg(test)]
mod tests {
    use sea_orm::ActiveValue::Set;

    use super::*;

    #[test]
    fn import_clears_unbundled_direct_hash_and_executable_references() {
        let game: ExportGameModel = serde_json::from_value(serde_json::json!({
            "posterHash": "deployment-a-poster",
            "discordWebhook": "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz_1234567890"
        }))
        .unwrap();
        let imported_game = imported_game_model(&game, "public".into(), "private".into());
        assert_eq!(imported_game.poster_hash, Set(None));
        assert_eq!(imported_game.discord_webhook, Set(None));

        let challenge: ExportChallengeModel = serde_json::from_value(serde_json::json!({
            "type": "DynamicContainer",
            "networkMode": "Isolated",
            "runtimeProfile": "microvm",
            "adCheckerImage": "/data/files/checkers/other-game/checker"
        }))
        .unwrap();
        let imported_challenge = imported_challenge_model(&challenge, 7, None, None);
        assert_eq!(
            imported_challenge.runtime_profile,
            Set(Some("microvm".into()))
        );
        assert_eq!(imported_challenge.ad_checker_image, Set(None));
        assert_eq!(
            imported_challenge.network_mode,
            Set(Some(NetworkMode::Isolated))
        );

        let managed: ExportChallengeModel = serde_json::from_value(serde_json::json!({
            "variantMode": "PerParticipation",
            "variantGeneratorImage": format!("sha256:{}", "a".repeat(64)),
            "variantGeneratorDigest": format!("sha256:{}", "a".repeat(64)),
            "variantGeneratorBuildContextSubdir": "generator",
            "variantGeneratorBuildStatus": "Success"
        }))
        .unwrap();
        let imported_managed = imported_challenge_model(&managed, 7, None, None);
        assert_eq!(
            imported_managed.variant_mode,
            Set(ChallengeVariantMode::Disabled)
        );
        assert_eq!(imported_managed.variant_generator_image, Set(None));
        assert_eq!(
            imported_managed.variant_generator_build_context_subdir,
            Set(None)
        );
        assert_eq!(
            imported_managed.variant_generator_build_status,
            Set(ChallengeBuildStatus::None)
        );
    }

    #[test]
    fn local_attachments_require_hash_verified_archive_bytes() {
        let bytes = b"portable attachment".to_vec();
        let hash = crate::utils::codec::sha256_hex(&bytes);
        let mut entries = BTreeMap::new();
        assert!(valid_bundled_blob(&entries, &hash).is_none());

        entries.insert(format!("files/{hash}"), b"tampered".to_vec());
        assert!(valid_bundled_blob(&entries, &hash).is_none());

        entries.insert(format!("files/{hash}"), bytes.clone());
        assert_eq!(valid_bundled_blob(&entries, &hash), Some(bytes.as_slice()));
    }
}
