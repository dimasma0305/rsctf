//! A team can inspect the organizer-selected starter for its own hosted service.
use super::{
    resolve_participation, AppError, AppResult, ChallengeType, CurrentUser, Path, SharedState,
    State,
};
use crate::services::ad::patches::{PatchChange, PatchManifest, Starter};
use crate::services::{
    bulk_export,
    live_roster::{self, LiveParticipationIdentity},
};
use crate::utils::upload::read_patch_zip;
use axum::{
    extract::Request,
    http::header,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use sqlx::PgPool;
use std::sync::Arc;

pub(super) mod activation;
pub(super) mod activity;
pub(super) mod builds;
#[cfg(debug_assertions)]
pub(super) mod playtest;
pub(super) mod revisions;
pub(super) mod source;
pub(super) mod ssh_comparison;
pub(super) mod ssh_recovery;
pub(super) mod unlock;
pub(super) async fn ssh_history(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    axum::extract::Query(page): axum::extract::Query<crate::services::byoc_tunnel::source::Page>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, access) = lock_starter(st.pg(), who, challenge).await?;
    let response = crate::services::byoc_tunnel::source::ssh_history(
        roster.transaction_mut(),
        service,
        page,
        access.is_some_and(|access| access.allow_recovery_download),
    )
    .await?;
    roster.release().await?;
    Ok(response)
}
#[cfg(test)]
mod tests;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    patch_allowed: bool,
    starter_tree: String,
    candidate_tree: String,
    base_revision: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison_revision: Option<i32>,
    changes: Vec<PatchChange>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StarterAccess {
    #[serde(flatten)]
    source: Starter,
    zip_patch_enabled: bool,
    allow_starter_download: bool,
    patch_unlocked: bool,
    starter_download_after_unlock: bool,
    #[serde(skip)]
    allow_recovery_download: bool,
}

async fn caller<'a>(
    st: &SharedState,
    user: &'a CurrentUser,
    game_id: i32,
) -> AppResult<LiveParticipationIdentity<'a>> {
    let part = resolve_participation(st, user, game_id).await?;
    Ok(LiveParticipationIdentity {
        user_id: user.id,
        expected_security_stamp: &user.security_stamp,
        game_id,
        team_id: part.team_id,
        participation_id: part.id,
    })
}

/// Hold the existing roster, game, division and challenge fences only while
/// deciding what may be returned. A slow upload never owns a pool connection.
async fn authorized_download(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
) -> AppResult<Starter> {
    let (roster, _, access) = lock_starter(pool, who, challenge).await?;
    let starter = access
        .filter(|a| a.allow_starter_download)
        .ok_or_else(missing)?
        .source;
    roster.release().await?;
    Ok(starter)
}

type SourceLock<T> = (crate::utils::single_flight::PgAdvisoryLock, i32, T);

async fn lock_source(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
) -> AppResult<SourceLock<Option<Starter>>> {
    let (roster, service, access) = lock_starter(pool, who, challenge).await?;
    if access
        .as_ref()
        .is_some_and(|access| access.zip_patch_enabled && !access.patch_unlocked)
    {
        return Err(AppError::Forbidden);
    }
    let source = access
        .filter(|access| access.zip_patch_enabled)
        .map(|access| access.source);
    Ok((roster, service, source))
}

async fn lock_recovery_download(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
) -> AppResult<SourceLock<Starter>> {
    let (roster, service, access) = lock_starter(pool, who, challenge).await?;
    let source = access
        .filter(|access| access.allow_recovery_download)
        .ok_or_else(missing)?
        .source;
    Ok((roster, service, source))
}

async fn lock_starter(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
) -> AppResult<SourceLock<Option<StarterAccess>>> {
    let (mut roster, service) = lock_team_service(pool, who, challenge).await?;
    let db = &mut **roster.transaction_mut();
    let (tree, size, zip_patch_enabled, legacy_download, after_unlock, patch_unlocked) =
        sqlx::query_as::<_, (Option<String>, Option<i32>, bool, bool, bool, bool)>(
        r#"SELECT starter.tree_id, starter.archive_bytes,
                  COALESCE(starter.zip_patch_enabled,FALSE), COALESCE(starter.allow_starter_download,FALSE),
                  COALESCE(starter.starter_download_after_unlock,FALSE),
                  EXISTS(SELECT 1 FROM "AdPatchUnlocks" WHERE service_id=$3)
             FROM "Games" g LEFT JOIN "AdPatchStarters" starter ON starter.challenge_id=$2
            WHERE g.id=$1 AND g.start_time_utc <= clock_timestamp() AND clock_timestamp() < g.end_time_utc"#,
        )
        .bind(who.game_id)
        .bind(challenge)
        .bind(service)
        .fetch_optional(db)
        .await
        .map_err(revisions::db_error)?
        .ok_or_else(|| AppError::not_found("Patch source is available during the game"))?;
    let access = tree
        .zip(size)
        .map(|(tree_id, archive_bytes)| StarterAccess {
            source: Starter {
                tree_id,
                archive_bytes,
            },
            zip_patch_enabled,
            allow_starter_download: if after_unlock {
                zip_patch_enabled && patch_unlocked
            } else {
                legacy_download
            },
            allow_recovery_download: legacy_download
                && (!after_unlock || (zip_patch_enabled && patch_unlocked)),
            patch_unlocked,
            starter_download_after_unlock: after_unlock,
        });
    Ok((roster, service, access))
}

async fn lock_team_service(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
) -> AppResult<(crate::utils::single_flight::PgAdvisoryLock, i32)> {
    let mut roster = live_roster::try_acquire_participation_fence(
        pool,
        who.user_id,
        who.expected_security_stamp,
        who.game_id,
        who.team_id,
        who.participation_id,
        true,
    )
    .await?
    .ok_or(AppError::Forbidden)?;
    let db = &mut **roster.transaction_mut();
    super::super::play::lock_visible_challenge_on(
        db,
        who.game_id,
        who.team_id,
        who.participation_id,
        challenge,
    )
    .await?;
    let service = sqlx::query_scalar::<_, i32>(
        r#"SELECT s.id FROM "AdTeamServices" s JOIN "GameChallenges" c
             ON c.id = s.challenge_id AND c.game_id = s.game_id
            WHERE s.game_id = $1 AND s.participation_id = $2 AND c.id = $3
              AND c."Type" = $4 AND NOT c.ad_self_hosted
            FOR SHARE OF s"#,
    )
    .bind(who.game_id)
    .bind(who.participation_id)
    .bind(challenge)
    .bind(ChallengeType::AttackDefense as i16)
    .fetch_optional(&mut *db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(|| AppError::not_found("Hosted team service not found"))?;
    Ok((roster, service))
}

fn missing() -> AppError {
    AppError::not_found("No starter ZIP is registered for this challenge")
}

async fn load(pool: &PgPool, challenge: i32, starter: &Starter) -> AppResult<Vec<u8>> {
    // No client-supplied hash and no fallback to the private build archive.
    sqlx::query_scalar(
        r#"SELECT archive FROM "AdPatchStarters"
        WHERE challenge_id = $1 AND tree_id = $2 AND archive_bytes = $3"#,
    )
    .bind(challenge)
    .bind(&starter.tree_id)
    .bind(starter.archive_bytes)
    .fetch_optional(pool)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .ok_or_else(missing)
}

async fn recheck(
    pool: &PgPool,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
    starter: &Starter,
) -> AppResult<()> {
    if authorized_download(pool, who, challenge).await? != *starter {
        return Err(AppError::conflict("Starter changed. Reload the challenge."));
    }
    Ok(())
}

pub async fn info(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    #[cfg(debug_assertions)] scope: Option<axum::Extension<playtest::Scope>>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, _, access) = lock_starter(st.pg(), who, challenge).await?;
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Info {
        #[serde(flatten)]
        access: StarterAccess,
        #[cfg(debug_assertions)]
        #[serde(skip_serializing_if = "Option::is_none")]
        dev_playtest: Option<bool>,
        patch_policy: Option<crate::services::ad::patches::edit_policy::PlayerPatchPolicy>,
        max_zip_bytes: usize,
    }
    let policy = if access.as_ref().is_some_and(|a| a.zip_patch_enabled) {
        crate::services::ad::patches::edit_policy::player_policy(
            roster.transaction_mut(),
            challenge,
        )
        .await
        .map_err(revisions::db_error)?
    } else {
        None
    };
    roster.release().await?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(
            access
                .filter(|a| a.zip_patch_enabled || a.allow_starter_download)
                .map(|access| Info {
                    #[cfg(debug_assertions)]
                    dev_playtest: scope
                        .filter(|s| {
                            access.zip_patch_enabled && s.permits(st.pg(), &user, who, challenge)
                        })
                        .map(|_| true),
                    access,
                    patch_policy: policy,
                    max_zip_bytes: crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES,
                }),
        ),
    )
        .into_response())
}

pub async fn download(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let starter = authorized_download(st.pg(), who, challenge).await?;
    let permit = match st
        .bulk_export_admission
        .acquire_starter(Arc::clone(&st.cache), starter.archive_bytes as usize * 2)
        .await
    {
        Ok(permit) => Arc::new(permit),
        Err(_) => return Ok(bulk_export::overload_response()),
    };
    let bytes = load(st.pg(), challenge, &starter).await?;
    recheck(st.pg(), who, challenge, &starter).await?;
    Ok((
        [
            (header::CACHE_CONTROL, "private, no-store"),
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"starter.zip\"",
            ),
        ],
        bulk_export::permitted_bytes_body(bytes, permit),
    )
        .into_response())
}

pub async fn preview(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge)): Path<(i32, i32)>,
    axum::extract::Query(query): axum::extract::Query<PreviewQuery>,
    request: Request,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, starter) = lock_source(st.pg(), who, challenge).await?;
    let starter = starter.ok_or_else(missing)?;
    let comparison_revision = match query.base {
        ComparisonBase::Latest => Some(head(roster.transaction_mut(), service).await?),
        ComparisonBase::Starter => None,
    };
    roster.release().await?;
    let uses_saved_tree = comparison_revision.is_some_and(|revision| revision > 0);
    let starter_bytes = if uses_saved_tree {
        0
    } else {
        starter.archive_bytes as usize
    };
    let (bytes, permit) = read_patch_zip(request, starter_bytes).await?;
    let (candidate, permit) = tokio::task::spawn_blocking(move || {
        PatchManifest::from_zip(&bytes).map(|manifest| (manifest, permit))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .map_err(AppError::bad_request)?;
    let baseline = match comparison_revision {
        Some(revision) if revision > 0 => {
            let (tree, record) = sqlx::query_as::<_, (String, String)>(
                r#"SELECT r.tree_id, t.manifest FROM "AdPatchRevisions" r
                   JOIN "AdPatchSourceTrees" t USING (service_id,tree_id)
                   WHERE r.service_id=$1 AND r.revision=$2"#,
            )
            .bind(service)
            .bind(revision)
            .fetch_optional(st.pg())
            .await
            .map_err(|e| AppError::internal(e.to_string()))?
            .ok_or_else(|| AppError::conflict("The team revision changed. Compare files again."))?;
            Baseline::Saved { tree, record }
        }
        _ => Baseline::Starter(load(st.pg(), challenge, &starter).await?),
    };
    let (candidate_tree, changes, manifest) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let baseline = baseline.manifest()?;
        Ok::<_, String>((
            candidate.tree_id(),
            candidate.changes_from(&baseline),
            candidate.to_record().map_err(|e| e.to_string())?,
        ))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .map_err(AppError::internal)?;
    let (mut roster, current_service, current_starter) =
        lock_source(st.pg(), who, challenge).await?;
    if service != current_service || current_starter.as_ref() != Some(&starter) {
        return Err(AppError::conflict(
            "Service or starter changed. Reopen the challenge.",
        ));
    }
    let base_revision = head(roster.transaction_mut(), service).await?;
    if comparison_revision.is_some_and(|revision| revision != base_revision) {
        return Err(AppError::conflict(
            "A teammate saved a revision. Compare files again.",
        ));
    }
    let patch_allowed = crate::services::ad::patches::edit_policy::allows(
        roster.transaction_mut(),
        challenge,
        &manifest,
    )
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    roster.release().await?;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(Preview {
            patch_allowed,
            starter_tree: starter.tree_id,
            candidate_tree,
            base_revision,
            comparison_revision,
            changes,
        }),
    )
        .into_response())
}

#[derive(serde::Deserialize)]
pub(crate) struct PreviewQuery {
    #[serde(default)]
    base: ComparisonBase,
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum ComparisonBase {
    #[default]
    Starter,
    Latest,
}

enum Baseline {
    Starter(Vec<u8>),
    Saved { tree: String, record: String },
}

impl Baseline {
    fn manifest(self) -> Result<PatchManifest, String> {
        match self {
            Self::Starter(bytes) => PatchManifest::from_zip(&bytes),
            Self::Saved { tree, record } => {
                let manifest = PatchManifest::from_record(&record).map_err(|e| e.to_string())?;
                if manifest.tree_id() != tree {
                    return Err("Saved patch manifest does not match its Git tree".into());
                }
                Ok(manifest)
            }
        }
    }
}

async fn head(db: &mut sqlx::PgConnection, service: i32) -> AppResult<i32> {
    sqlx::query_scalar::<_, i32>(
        r#"SELECT revision FROM "AdPatchRevisions" WHERE service_id=$1 ORDER BY revision DESC LIMIT 1"#,
    )
    .bind(service)
    .fetch_optional(db)
    .await
    .map(|revision| revision.unwrap_or(0))
    .map_err(|e| AppError::internal(e.to_string()))
}
