//! Transactional revision storage shared by player saves and debug-only QA imports.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::revisions::{commit_id, SourceTree};
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, Postgres, QueryBuilder};

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Revision {
    pub(crate) revision: i32,
    commit_id: String,
    parent_id: String,
    tree_id: String,
    #[serde(with = "crate::utils::datetime::millis")]
    created_at: DateTime<Utc>,
}

pub(crate) async fn save_on(
    db: &mut PgConnection,
    who: LiveParticipationIdentity<'_>,
    service: i32,
    starter_tree: &str,
    expected: i32,
    tree: SourceTree,
) -> AppResult<Revision> {
    // A retry with the same parent and content returns the original receipt,
    // even if a second teammate has since appended another revision.
    let existing = sqlx::query_as::<_, Revision>(
        r#"SELECT revision, commit_id, parent_id, tree_id, created_at
        FROM "AdPatchRevisions" WHERE service_id=$1 AND revision=$2"#,
    )
    .bind(service)
    .bind(expected + 1)
    .fetch_optional(&mut *db)
    .await?;
    if let Some(existing) = existing {
        if existing.tree_id == tree.oid {
            return Ok(existing);
        }
        return Err(AppError::conflict(
            "A teammate saved another revision. Refresh the history.",
        ));
    }
    let head = sqlx::query_as::<_, Revision>(
        r#"SELECT revision, commit_id, parent_id, tree_id, created_at
        FROM "AdPatchRevisions" WHERE service_id=$1 ORDER BY revision DESC LIMIT 1"#,
    )
    .bind(service)
    .fetch_optional(&mut *db)
    .await?;
    if head.as_ref().map_or(0, |r| r.revision) != expected {
        return Err(AppError::conflict("Revision changed. Refresh the history."));
    }
    if let Some(ref head) = head {
        if head.tree_id == tree.oid {
            return Err(AppError::conflict(
                "These files already match the latest revision.",
            ));
        }
    } else if tree.oid == starter_tree {
        return Err(AppError::conflict("These files already match the starter."));
    }
    if expected >= 4096 {
        return Err(AppError::conflict(
            "The private source history contains 4096 revisions.",
        ));
    }
    let parent_id = head
        .map(|r| r.commit_id)
        .unwrap_or_else(|| commit_id(starter_tree, None, None, 0));
    store_tree(db, service, &tree).await?;
    let now = Utc::now();
    let commit = commit_id(
        &tree.oid,
        Some(&parent_id),
        Some(who.user_id),
        now.timestamp(),
    );
    let saved = sqlx::query_as::<_, Revision>(r#"INSERT INTO "AdPatchRevisions" (service_id,revision,tree_id,parent_id,commit_id,actor_id,created_at)
        SELECT $1,$2,$3,$4,$5,$6,$7 FROM "Games" WHERE id=$8 AND start_time_utc <= clock_timestamp() AND end_time_utc > clock_timestamp()
        RETURNING revision,commit_id,parent_id,tree_id,created_at"#)
        .bind(service).bind(expected + 1).bind(tree.oid).bind(parent_id).bind(commit).bind(who.user_id).bind(now).bind(who.game_id)
        .fetch_optional(&mut *db).await?.ok_or_else(|| AppError::conflict("The game has ended."))?;
    if !tree.shared_changes.is_empty() {
        sqlx::query(
            r#"INSERT INTO "AdSharedPatchChanges"(service_id,revision,changes)
             SELECT $1,$2,$3 FROM "AdPatchActivityPolicies" WHERE game_id=$4 AND enabled AND NOT live_only"#,
        )
        .bind(service)
        .bind(saved.revision)
        .bind(sqlx::types::Json(tree.shared_changes))
        .bind(who.game_id)
        .execute(db)
        .await?;
    }
    Ok(saved)
}

async fn store_tree(db: &mut PgConnection, service: i32, tree: &SourceTree) -> AppResult<()> {
    let new_tree = sqlx::query(
        r#"INSERT INTO "AdPatchSourceTrees" (service_id,tree_id,manifest)
        VALUES ($1,$2,$3) ON CONFLICT (service_id,tree_id) DO NOTHING"#,
    )
    .bind(service)
    .bind(&tree.oid)
    .bind(&tree.manifest)
    .execute(&mut *db)
    .await?
    .rows_affected()
        > 0;
    if !new_tree {
        return Ok(());
    }
    let ids: Vec<_> = tree.blobs.iter().map(|blob| &blob.oid[..]).collect();
    let saved: std::collections::BTreeMap<String,i32> = sqlx::query_as(
        r#"SELECT oid,octet_length(payload) FROM "AdPatchSourceBlobs" WHERE service_id=$1 AND oid=ANY($2)"#,
    )
    .bind(service)
    .bind(&ids)
    .fetch_all(&mut *db)
    .await
    ?
    .into_iter()
    .collect();
    let missing = tree.storage_plan(&saved, crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES);
    // Charge only new bytes. The fixed allowance covers the keys and row
    // metadata of tiny files. This counter rolls back with the objects.
    let charge = tree.manifest.len() as i64
        + 192
        + missing
            .iter()
            .map(|blob| {
                blob.data.len() as i64 + saved.get(&blob.oid).map_or(192, |old| -i64::from(*old))
            })
            .sum::<i64>();
    sqlx::query(r#"INSERT INTO "AdPatchSourceUsage" (service_id,used_bytes) VALUES ($1,0) ON CONFLICT (service_id) DO NOTHING"#)
        .bind(service).execute(&mut *db).await?;
    let admitted = sqlx::query(
        r#"UPDATE "AdPatchSourceUsage" SET used_bytes=used_bytes+$2 WHERE service_id=$1 AND used_bytes+$2<=536870912"#,
    )
    .bind(service)
    .bind(charge)
    .execute(&mut *db)
    .await?;
    if admitted.rows_affected() == 0 {
        return Err(AppError::conflict(
            "This service has reached its 512 MiB private source history budget.",
        ));
    }
    for chunk in missing.chunks(100) {
        let mut query = QueryBuilder::<Postgres>::new(
            r#"INSERT INTO "AdPatchSourceBlobs" (service_id, oid, deflated, raw_size, payload) "#,
        );
        query
            .push_values(chunk, |mut row, blob| {
                row.push_bind(service)
                    .push_bind(&blob.oid)
                    .push_bind(blob.deflated)
                    .push_bind(blob.raw_size)
                    .push_bind(&blob.data[..]);
            })
            .push(" ON CONFLICT (service_id,oid) DO UPDATE SET deflated=EXCLUDED.deflated, payload=EXCLUDED.payload");
        query.build().execute(&mut *db).await?;
    }
    Ok(())
}
