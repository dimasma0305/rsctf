//! Validate and register the original source distributed to hosted A&D teams.

use super::{ssh_sources::SshSource, PatchManifest};
use crate::utils::{
    enums::ChallengeType,
    error::{AppError, AppResult},
};
use sqlx::PgConnection;

pub(crate) struct Registration {
    pub(crate) tree_id: String,
    pub(crate) ssh_sources: Vec<SshSource>,
}

impl Registration {
    pub(crate) fn from_zip(archive: &[u8]) -> Result<Self, String> {
        let manifest = PatchManifest::from_zip(archive)?;
        Self::from_manifest(archive, &manifest)
    }

    pub(crate) fn from_manifest(archive: &[u8], manifest: &PatchManifest) -> Result<Self, String> {
        let zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| e.to_string())?;
        for entry in zip.file_names() {
            let path = entry.map_err(|e| e.to_string())?;
            if path.split('/').any(|part| part == ".rsctf-data-dir") {
                return Err("Remove .rsctf-data-dir from the starter ZIP. Hosted A&D ZIP-patch services are stateless. Use bounded memory or recreate data at startup.".into());
            }
        }
        Ok(Self {
            tree_id: manifest.tree_id(),
            ssh_sources: manifest.ssh_sources(archive)?,
        })
    }
}

/// Lock the same source row used by the starter-binding trigger. An unbuilt
/// starter remains pending until build_for_publication verifies its first image.
pub(crate) async fn registration_image(
    connection: &mut PgConnection,
    challenge_id: i32,
) -> AppResult<Option<String>> {
    let approved=sqlx::query_scalar::<_,Option<String>>(r#"SELECT CASE WHEN build_status=1 THEN build_image_digest END FROM "GameChallenges" WHERE id=$1 FOR UPDATE"#)
        .bind(challenge_id).fetch_one(connection).await.map_err(|e|AppError::internal(e.to_string()))?;
    Ok(approved)
}

/// Seed the organizer's starter before kickoff. An existing starter belongs to
/// the challenge editor, which alone may replace it with an expected tree ID.
pub(crate) async fn seed_from_repository(
    connection: &mut PgConnection,
    game_id: i32,
    challenge_id: i32,
    archive: &[u8],
    registration: &Registration,
    zip_patch: bool,
    allow_download: bool,
) -> AppResult<()> {
    if let Some(reference) = registration_image(connection, challenge_id).await? {
        crate::services::container::stateless::inspect_approved(&reference).await?;
    }
    sqlx::query(
        r#"WITH hosted AS MATERIALIZED (
             SELECT c.id, g.start_time_utc
               FROM "Games" g JOIN "GameChallenges" c ON c.game_id=g.id
              WHERE g.id=$1 AND c.id=$2 AND c."Type"=$3
                AND NOT c.ad_self_hosted AND NOT c.deletion_pending AND NOT g.deletion_pending
              FOR SHARE OF g FOR UPDATE OF c
           )
           INSERT INTO "AdPatchStarters" (challenge_id,tree_id,archive,ssh_sources,zip_patch_enabled,allow_starter_download)
           SELECT h.id,$4,$5,$6,$7,$8 FROM hosted h
            WHERE h.start_time_utc > clock_timestamp()
           ON CONFLICT (challenge_id) DO NOTHING"#,
    )
    .bind(game_id)
    .bind(challenge_id)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(&registration.tree_id)
    .bind(archive)
    .bind(sqlx::types::Json(&registration.ssh_sources))
    .bind(zip_patch)
    .bind(allow_download)
    .execute(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}

/// Change access without replacing the pinned source or touching saved revisions.
pub(crate) async fn update_access(
    connection: &mut PgConnection,
    challenge_id: i32,
    zip_patch: Option<bool>,
    allow_download: Option<bool>,
    after_unlock: Option<bool>,
    share_deployed_zips: Option<bool>,
) -> AppResult<()> {
    sqlx::query(
        r#"WITH hosted AS MATERIALIZED (
               SELECT id FROM "GameChallenges" WHERE id=$1 AND "Type"=$4
                 AND (NOT ad_self_hosted OR ($2 IS FALSE AND $3 IS FALSE AND $5 IS FALSE))
                 AND NOT deletion_pending FOR UPDATE
           )
           UPDATE "AdPatchStarters" SET
               zip_patch_enabled=COALESCE($2,zip_patch_enabled),
               zip_proof_after=CASE WHEN $2 IS TRUE AND NOT zip_patch_enabled
                   THEN clock_timestamp() ELSE zip_proof_after END,
               allow_starter_download=COALESCE($3,allow_starter_download),
               starter_download_after_unlock=COALESCE($5,starter_download_after_unlock),
               share_deployed_zips=COALESCE($6,share_deployed_zips)
           FROM hosted WHERE challenge_id=hosted.id
             AND (zip_patch_enabled IS DISTINCT FROM COALESCE($2,zip_patch_enabled)
               OR allow_starter_download IS DISTINCT FROM COALESCE($3,allow_starter_download)
               OR starter_download_after_unlock IS DISTINCT FROM COALESCE($5,starter_download_after_unlock)
               OR share_deployed_zips IS DISTINCT FROM COALESCE($6,share_deployed_zips))"#,
    )
    .bind(challenge_id)
    .bind(zip_patch)
    .bind(allow_download)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(after_unlock)
    .bind(share_deployed_zips)
    .execute(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}
