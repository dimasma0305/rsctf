//! Database snapshot, compare-and-swap publication and transactional audit.
use super::{Preview, Settings};
use crate::{
    app_state::SharedState,
    middlewares::privilege_authentication::CurrentUser,
    utils::{
        enums::ChallengeType,
        error::{AppError, AppResult},
    },
};

pub(super) fn database(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

#[derive(sqlx::FromRow)]
pub(super) struct Snapshot {
    pub binding: i32,
    pub challenge: i32,
    pub game: i32,
    pub source: String,
    pub original_archive: String,
    pub repo_url: String,
    pub git_ref: Option<String>,
    pub token: Option<String>,
    pub tree: String,
    pub policy: Option<serde_json::Value>,
    pub recipe: Option<String>,
    pub download: bool,
    pub gated: bool,
    pub share_deployed_zips: bool,
    pub fingerprint: serde_json::Value,
}

impl Snapshot {
    pub(super) fn settings(&self) -> Settings {
        Settings {
            patch_policy: self.policy.clone(),
            build_dockerfile: self.recipe.clone(),
            allow_starter_download: self.download,
            starter_download_after_unlock: self.gated,
            share_deployed_zips: self.share_deployed_zips,
        }
    }
}

/// Include only configuration from the binding/game: scan status and round
/// counters may advance while a preview is reviewed. Starter xmin fences even
/// A -> B -> A writes, without serializing unrelated gameplay behind I/O.
pub(super) async fn load(
    db: &mut sqlx::PgConnection,
    binding: i32,
    challenge: i32,
) -> AppResult<Snapshot> {
    sqlx::query_as::<_, Snapshot>(r#"
        SELECT b.id AS binding, c.id AS challenge, g.id AS game,
               c.source_yaml_path AS source, c.original_archive_blob_path AS original_archive,
               b.repo_url, b.git_ref, b.github_token AS token, s.tree_id AS tree,
               s.edit_policy AS policy, s.build_dockerfile AS recipe,
               s.allow_starter_download AS download, s.starter_download_after_unlock AS gated,
               s.share_deployed_zips,
               jsonb_build_array(c.xmin::text, s.xmin::text,
                   b.repo_url, b.git_ref, b.github_token, g.repo_binding_id,
                   g.configuration_revision, g.challenge_configuration_revision) AS fingerprint
          FROM "RepoBindings" b JOIN "Games" g ON g.repo_binding_id=b.id
          JOIN "GameChallenges" c ON c.game_id=g.id
          JOIN "AdPatchStarters" s ON s.challenge_id=c.id
         WHERE b.id=$1 AND c.id=$2 AND c."Type"=$3
           AND NOT g.deletion_pending AND NOT c.deletion_pending AND NOT c.ad_self_hosted
           AND s.zip_patch_enabled AND c.source_yaml_path IS NOT NULL
           AND c.original_archive_blob_path IS NOT NULL
    "#)
    .bind(binding).bind(challenge).bind(ChallengeType::AttackDefense as i16)
    .fetch_optional(db).await.map_err(database)?
    .ok_or_else(|| AppError::conflict(
        "Reconciliation requires an existing hosted ZIP challenge with a retained repository package; use a maintenance window",
    ))
}

pub(super) async fn publish(
    st: &SharedState,
    admin: &CurrentUser,
    state: &Snapshot,
    preview: &Preview,
) -> AppResult<()> {
    // Same game -> definition order as ordinary imports, but deliberately no
    // epoch-open exception in that path. This transaction owns only patch metadata.
    let mut control = crate::services::ad_engine::acquire_ad_game_lock(&st.db, state.game).await?;
    super::super::fence::try_definition(control.transaction_mut(), state.game, state.challenge)
        .await?;
    let db = &mut **control.transaction_mut();
    // Hold row locks through CAS and audit, including auth revocation and binding
    // changes made by writers which don't participate in the domain fence.
    sqlx::query(r#"SELECT id FROM "RepoBindings" WHERE id=$1 FOR SHARE"#)
        .bind(state.binding)
        .execute(&mut *db)
        .await
        .map_err(database)?;
    sqlx::query(r#"SELECT id FROM "Games" WHERE id=$1 FOR SHARE"#)
        .bind(state.game)
        .execute(&mut *db)
        .await
        .map_err(database)?;
    sqlx::query(r#"SELECT id FROM "GameChallenges" WHERE id=$1 FOR UPDATE"#)
        .bind(state.challenge)
        .execute(&mut *db)
        .await
        .map_err(database)?;
    sqlx::query(r#"SELECT challenge_id FROM "AdPatchStarters" WHERE challenge_id=$1 FOR UPDATE"#)
        .bind(state.challenge)
        .execute(&mut *db)
        .await
        .map_err(database)?;
    let authorized = sqlx::query_scalar::<_, uuid::Uuid>(
        r#"
        SELECT id FROM "AspNetUsers" WHERE id=$1 AND role IN ($2,$4) AND security_stamp=$3 FOR SHARE
    "#,
    )
    .bind(admin.id)
    .bind(crate::utils::enums::Role::Admin as i16)
    .bind(&admin.security_stamp)
    .bind(crate::utils::enums::Role::SuperAdmin as i16)
    .fetch_optional(&mut *db)
    .await
    .map_err(database)?;
    if authorized.is_none() {
        return Err(AppError::Forbidden);
    }
    let current = load(db, state.binding, state.challenge).await?;
    if current.fingerprint != state.fingerprint {
        return Err(AppError::conflict("Patch settings changed; preview again"));
    }
    sqlx::query(
        r#"UPDATE "AdPatchStarters"
        SET edit_policy=$2, build_dockerfile=$3, allow_starter_download=$4,
            starter_download_after_unlock=$5, share_deployed_zips=$6 WHERE challenge_id=$1"#,
    )
    .bind(state.challenge)
    .bind(&preview.proposed.patch_policy)
    .bind(&preview.proposed.build_dockerfile)
    .bind(preview.proposed.allow_starter_download)
    .bind(preview.proposed.starter_download_after_unlock)
    .bind(preview.proposed.share_deployed_zips)
    .execute(&mut *db)
    .await
    .map_err(database)?;
    // No source, archive, unlock fence, revision, image, candidate or service row
    // is changed. The scan remains PolicyBlocked: this is not a full import.
    sqlx::query(
        r#"INSERT INTO "Logs" (time_utc, level, logger, message, user_name, status)
        VALUES (clock_timestamp(),'Information','PatchSettingsReconciliation',$1,$2,'Success')"#,
    )
    .bind(format!(
        "Administrator {} applied patch settings for challenge {} from binding {} commit {} (preview {})",
        admin.id, state.challenge, state.binding, preview.source_commit, preview.expected_revision
    ))
    .bind(&admin.name)
    .execute(db)
    .await
    .map_err(database)?;
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))
}
