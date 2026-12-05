//! Configure a hosted challenge using only the organizer's pinned starter.
use super::PatchManifest;
use anyhow::{ensure, Context};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayerPatchPolicy {
    editable_directory: String,
    protected_files: Vec<String>,
    preserve_executable_permissions: bool,
}

/// Preview and save use the same complete candidate projection, independently
/// of the baseline selected for displaying a diff. Saving always rechecks it.
pub(crate) async fn allows(
    db: &mut sqlx::PgConnection,
    challenge: i32,
    manifest: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT rsctf_patch_allowed(edit_policy,tree_id,$2) FROM "AdPatchStarters"
           WHERE challenge_id=$1 FOR SHARE"#,
    )
    .bind(challenge)
    .bind(manifest)
    .fetch_one(db)
    .await
}

/// Only exceptions inside the editable directory are needed to explain the rule.
pub(crate) async fn player_policy(
    db: &mut sqlx::PgConnection,
    challenge: i32,
) -> Result<Option<PlayerPatchPolicy>, sqlx::Error> {
    sqlx::query_as(
        r#"SELECT edit_policy->>'directory' AS editable_directory,
                  ARRAY(SELECT path FROM jsonb_object_keys(edit_policy->'protected') AS p(path)
                         WHERE starts_with(path, (edit_policy->>'directory') || '/')
                         ORDER BY path) AS protected_files,
                  edit_policy ? 'fileModes' AS preserve_executable_permissions
             FROM "AdPatchStarters" WHERE challenge_id=$1 AND edit_policy IS NOT NULL"#,
    )
    .bind(challenge)
    .fetch_optional(db)
    .await
}

fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 256
        && !path.contains(['\\', '\0'])
        && path.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.eq_ignore_ascii_case(".git")
        })
}

pub(crate) fn projection(
    starter: PatchManifest,
    directory: &str,
    exceptions: &[String],
    preserve_executable_permissions: bool,
) -> anyhow::Result<Value> {
    ensure!(valid_path(directory), "invalid editable directory");
    let prefix = format!("{directory}/");
    ensure!(
        starter.0.keys().any(|p| p.starts_with(&prefix)),
        "editable directory absent from starter"
    );
    let exceptions: BTreeSet<_> = exceptions.iter().map(String::as_str).collect();
    for path in &exceptions {
        ensure!(
            path.starts_with(&prefix) && starter.0.contains_key(*path),
            "protected file absent from editable directory"
        );
    }
    let tree = starter.tree_id();
    let file_modes = preserve_executable_permissions.then(|| {
        starter
            .0
            .iter()
            .map(|(path, file)| (path.clone(), file.mode))
            .collect::<BTreeMap<_, _>>()
    });
    let protected: BTreeMap<_, _> = starter
        .0
        .into_iter()
        .filter(|(path, _)| !path.starts_with(&prefix) || exceptions.contains(path.as_str()))
        .map(|(path, file)| (path, (hex::encode(file.digest), file.mode)))
        .collect();
    let mut policy = json!({"tree":tree,"directory":directory,"protected":protected});
    if let Some(file_modes) = file_modes {
        policy["fileModes"] = json!(file_modes);
    }
    Ok(policy)
}

pub async fn configure(
    pool: &PgPool,
    challenge: i32,
    directory: String,
    exceptions: Vec<String>,
) -> anyhow::Result<()> {
    let (tree, zip): (String, Vec<u8>) =
        sqlx::query_as(r#"SELECT tree_id,archive FROM "AdPatchStarters" WHERE challenge_id=$1"#)
            .bind(challenge)
            .fetch_optional(pool)
            .await?
            .context("challenge has no registered starter")?;
    let policy = tokio::task::spawn_blocking(move || {
        projection(
            PatchManifest::from_zip(&zip).map_err(anyhow::Error::msg)?,
            &directory,
            &exceptions,
            false,
        )
    })
    .await??;
    ensure!(
        policy["tree"].as_str() == Some(tree.as_str()),
        "starter identity mismatch"
    );
    ensure!(
        store(pool, challenge, &tree, &policy).await?,
        "starter changed while configuring the policy"
    );
    Ok(())
}

pub(crate) async fn store<'a>(
    db: impl sqlx::PgExecutor<'a>,
    challenge: i32,
    tree: &str,
    policy: &Value,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        r#"UPDATE "AdPatchStarters" SET edit_policy=$3 WHERE challenge_id=$1 AND tree_id=$2"#,
    )
    .bind(challenge)
    .bind(tree)
    .bind(policy)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}
