//! A maintenance image replacement starts a new hosted patch runtime generation.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use super::database_error;
use crate::utils::error::{AppError, AppResult};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Plan {
    pub(super) image: String,
    previous_base: Option<String>,
    generation: i64,
    tree: String,
    recipe: Option<String>,
}

pub(super) fn validate_source(before: &Value, after: &Value) -> AppResult<()> {
    for field in ["original_archive_blob_path", "build_context_subdir"] {
        if before.get(field) != after.get(field) {
            return Err(AppError::conflict(
                "Hosted ZIP maintenance cannot replace organizer source or the starter context. A versioned starter migration is required; retain the registered source package for an image-only rollout",
            ));
        }
    }
    Ok(())
}

pub(super) async fn prepare(
    db: &mut PgConnection,
    challenge: i32,
    before: &Value,
    after: &Value,
    image: &str,
) -> AppResult<Option<Plan>> {
    let _permit = crate::utils::upload::reserve_buffered(
        3 * crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES,
    )?;
    #[derive(sqlx::FromRow)]
    struct Starter {
        runtime_image_ref: Option<String>,
        runtime_generation: i64,
        tree_id: String,
        build_dockerfile: Option<String>,
        zip_patch_enabled: bool,
        archive: Vec<u8>,
    }
    let starter: Option<Starter> = sqlx::query_as(
        r#"SELECT runtime_image_ref,runtime_generation,tree_id,build_dockerfile,
           zip_patch_enabled,archive FROM "AdPatchStarters" WHERE challenge_id=$1 FOR UPDATE"#,
    )
    .bind(challenge)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    let Some(starter) = starter else {
        return Ok(None);
    };
    validate_source(before, after)?;
    if starter.runtime_image_ref.as_deref() == Some(image)
        && before.get("build_image_digest") == after.get("build_image_digest")
        && before.get("runtime_profile") == after.get("runtime_profile")
    {
        return Ok(None);
    }
    // Use the same constrained organizer recipe as ordinary private builds.
    // No team revision or uploaded Dockerfile participates in this decision.
    let recipe = starter.build_dockerfile.clone();
    let expected_tree = starter.tree_id.clone();
    tokio::task::spawn_blocking(move || -> AppResult<()> {
        use std::io::Read;
        let manifest = crate::services::ad::patches::PatchManifest::from_zip(&starter.archive)
            .map_err(AppError::bad_request)?;
        if manifest.tree_id() != expected_tree {
            return Err(AppError::conflict("Registered starter archive does not match its tree"));
        }
        if starter.zip_patch_enabled {
            let bytes = match recipe {
                Some(recipe) => recipe.into_bytes(),
                None => {
                    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(starter.archive))
                        .map_err(|_| AppError::conflict("Invalid registered starter archive"))?;
                    let mut bytes = Vec::new();
                    archive.by_name("Dockerfile")
                        .map_err(|_| AppError::conflict("Registered starter has no Dockerfile"))?
                        .take(65537).read_to_end(&mut bytes)
                        .map_err(|_| AppError::conflict("Cannot read registered starter recipe"))?;
                    bytes
                }
            };
            crate::services::ad::patches::builds::validate_recipe(&bytes)
                .map_err(|_| AppError::conflict("Hosted ZIP maintenance requires an offline organizer recipe using FROM rsctf-starter"))?;
        }
        Ok(())
    }).await.map_err(|error| AppError::internal(error.to_string()))??;
    Ok(Some(Plan {
        image: image.into(),
        previous_base: starter.runtime_image_ref,
        generation: starter.runtime_generation,
        tree: starter.tree_id,
        recipe: starter.build_dockerfile,
    }))
}

/// Called in the final resume transaction, after every affected backend has
/// retired and while the challenge is disabled. Completed windows never replay
/// this mutation. A failed transaction preserves the Applying checkpoint.
pub(super) async fn apply(
    db: &mut PgConnection,
    window: Uuid,
    challenge: i32,
    plan: &Plan,
) -> AppResult<()> {
    let live: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM "AdTeamServices" WHERE challenge_id=$1
           AND (NULLIF(container_id,'') IS NOT NULL OR host<>'' OR port<>0))"#,
    )
    .bind(challenge)
    .fetch_one(&mut *db)
    .await
    .map_err(database_error)?;
    if live {
        return Err(AppError::conflict(
            "Retire all hosted services before publishing the maintenance image",
        ));
    }
    let changed = sqlx::query(
        r#"UPDATE "AdPatchStarters" st SET runtime_image_ref=$2,awaiting_image_build=false,
           runtime_generation=st.runtime_generation+1
           FROM "GameChallenges" ch
           WHERE st.challenge_id=$1 AND st.runtime_generation=$3 AND st.tree_id=$4
             AND st.runtime_image_ref IS NOT DISTINCT FROM $5
             AND st.build_dockerfile IS NOT DISTINCT FROM $6
             AND ch.id=st.challenge_id AND NOT ch.is_enabled
             AND ch.build_status=1 AND btrim(ch.build_image_digest)=$2"#,
    )
    .bind(challenge)
    .bind(&plan.image)
    .bind(plan.generation)
    .bind(&plan.tree)
    .bind(&plan.previous_base)
    .bind(&plan.recipe)
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    if changed.rows_affected() != 1 {
        return Err(AppError::conflict(
            "The registered patch starter changed during maintenance",
        ));
    }
    sqlx::query(
        r#"INSERT INTO "AdPatchMaintenanceServiceImages"
           (window_id,service_id,published_image_ref,previous_image_ref)
           SELECT $1,id,published_image_ref,previous_image_ref FROM "AdTeamServices"
           WHERE challenge_id=$2 ON CONFLICT DO NOTHING"#,
    )
    .bind(window)
    .bind(challenge)
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    // Pre-pin the next publication so the image-history trigger cannot record
    // the superseded organizer image or an active private patch as a rollback.
    sqlx::query(
        r#"UPDATE "AdTeamServices" SET published_image_ref=$2,
           published_image_backend=NULL,previous_image_ref=NULL WHERE challenge_id=$1"#,
    )
    .bind(challenge)
    .bind(&plan.image)
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    sqlx::query(
        r#"UPDATE "AdPatchBuilds" b SET status='Replaced',phase=NULL,claim=NULL,claimed_by=NULL
           FROM "AdTeamServices" s WHERE b.service_id=s.id AND s.challenge_id=$1
             AND b.status IN ('Queued','Building','Ready')"#,
    )
    .bind(challenge)
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(crate) async fn job_generation_current(
    pool: &sqlx::PgPool,
    challenge: i32,
    generation: i64,
) -> AppResult<bool> {
    sqlx::query_scalar(
        r#"SELECT NOT EXISTS(SELECT 1 FROM "AdPatchStarters"
           WHERE challenge_id=$1 AND runtime_generation<>$2)"#,
    )
    .bind(challenge)
    .bind(generation)
    .fetch_one(pool)
    .await
    .map_err(database_error)
}
