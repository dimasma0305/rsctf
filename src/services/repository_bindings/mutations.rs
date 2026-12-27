use super::*;

pub(crate) async fn commit_already_applied(
    st: &SharedState,
    binding: &repo_binding::Model,
    commit_sha: Option<&str>,
    manual: bool,
) -> AppResult<bool> {
    let Some(commit_sha) = commit_sha else {
        return Ok(false);
    };
    if binding.scan_outcome == RepoScanOutcome::LiveContent.as_str()
        || binding.scan_outcome == RepoScanOutcome::PolicyBlocked.as_str()
        || binding.last_commit_sha.as_deref() != Some(commit_sha)
    {
        return Ok(false);
    }
    let clean = sqlx::query_scalar::<_, bool>(
        r#"SELECT commit_sha IS NOT DISTINCT FROM $2 AND failures = 0 AND outcome IN ('Success', 'NoChange')
             FROM "RepoBindingScans"
            WHERE binding_id = $1
            ORDER BY id DESC
            LIMIT 1"#,
    )
    .bind(binding.id)
    .bind(commit_sha)
    .fetch_optional(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .unwrap_or(false);
    if !clean {
        return Ok(false);
    }
    // A crash after publishing a digest may leave routes to switch even
    // when the last recorded scan and the current branch tip agree.
    let pending: bool = sqlx::query_scalar(
        r#"SELECT EXISTS (SELECT 1 FROM "RepositoryRuntimeTargets" r
             JOIN "GameChallenges" d ON d.id=r.challenge_id
             JOIN "Games" g ON g.id=d.game_id AND g.repo_binding_id=r.binding_id
             WHERE r.binding_id=$1 AND NOT d.deletion_pending AND NOT g.deletion_pending
               AND d.is_enabled AND r.digest=d.build_image_digest)"#,
    )
    .bind(binding.id)
    .fetch_one(st.pg())
    .await?;
    if pending {
        return Ok(false);
    }
    let generators = sqlx::query_scalar::<_, String>(
        r#"SELECT challenge.variant_generator_image
             FROM "GameChallenges" challenge
             JOIN "Games" game ON game.id = challenge.game_id
            WHERE game.repo_binding_id = $1
              AND game.deletion_pending = FALSE
              AND challenge.deletion_pending = FALSE
              AND challenge.variant_generator_build_context_subdir = 'generator'
              AND challenge.variant_generator_build_status = 1
              AND challenge.variant_generator_image IS NOT NULL"#,
    )
    .bind(binding.id)
    .fetch_all(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    for image in generators {
        if !st.containers.image_exists(&image).await {
            return Ok(false);
        }
    }
    if manual {
        let paths = sqlx::query_scalar::<_, String>(
            r#"SELECT DISTINCT challenge.ad_checker_image
             FROM "GameChallenges" challenge JOIN "Games" game ON game.id = challenge.game_id
             WHERE game.repo_binding_id = $1 AND NOT game.deletion_pending
               AND NOT challenge.deletion_pending
               AND NULLIF(BTRIM(challenge.ad_checker_image), '') IS NOT NULL LIMIT 257"#,
        )
        .bind(binding.id)
        .fetch_all(st.pg())
        .await?;
        let check = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            for path in paths {
                if crate::services::git_sync::validate_checker_environment(
                    std::path::Path::new(&st.config.storage_root),
                    &path,
                )
                .await
                .is_err()
                {
                    return false;
                }
            }
            true
        })
        .await;
        if !matches!(check, Ok(true)) {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn remove_repo_checkout(path: &std::path::Path) -> AppResult<()> {
    let metadata = match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(AppError::internal(format!(
                "inspect repository checkout {} before removal: {error}",
                path.display()
            )));
        }
    };
    let result = if metadata.file_type().is_dir() {
        tokio::fs::remove_dir_all(path).await
    } else {
        // A checkout path should be a directory. Unlink an unexpected file or
        // symlink itself instead of following it outside the repository root.
        tokio::fs::remove_file(path).await
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::internal(format!(
            "remove repository checkout {}: {error}",
            path.display()
        ))),
    }
}

/// Serialize binding configuration changes with scans and push-back. The row is
/// loaded only after the checkout fence, so a waiter cannot reapply stale state.
pub(crate) async fn update_repo_binding_record(
    st: &SharedState,
    id: i32,
    m: RepoBindingUpdateModel,
) -> AppResult<repo_binding::Model> {
    let dest = std::path::PathBuf::from(&st.config.storage_root)
        .join("repos")
        .join(id.to_string());
    let _checkout = crate::services::git_sync::lock_checkout_distributed(st.pg(), &dest).await?;
    let existing = repo_binding::Entity::find_by_id(id)
        .one(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("Repo binding not found"))?;
    let interval = m
        .interval_seconds
        .map(crate::services::repo_binding_scheduler::validate_interval)
        .transpose()?;
    let status = m
        .status
        .as_deref()
        .map(|value| match value {
            "Active" => Ok(RepoWatchStatus::Active),
            "Paused" => Ok(RepoWatchStatus::Paused),
            _ => Err(AppError::bad_request("status must be Active or Paused")),
        })
        .transpose()?;
    let token = m
        .github_token
        .as_ref()
        .map(|value| (!value.trim().is_empty()).then(|| value.trim().to_string()));
    let effective_has_token = token
        .as_ref()
        .map(|value| value.is_some())
        .unwrap_or_else(|| {
            existing
                .github_token
                .as_deref()
                .is_some_and(|value| !value.is_empty())
        });
    let effective_push = m.push_on_edit.unwrap_or(existing.push_on_edit);
    if effective_push && !effective_has_token {
        return Err(AppError::bad_request(
            "pushOnEdit requires a repository access token",
        ));
    }
    let resumed =
        existing.status == RepoWatchStatus::Paused && status == Some(RepoWatchStatus::Active);
    let retry_requested = resumed || m.r#ref.is_some() || m.github_token.is_some();
    let mut model: repo_binding::ActiveModel = existing.into();
    if let Some(value) = m.r#ref {
        model.git_ref = Set(crate::services::git_sync::validate_git_ref(Some(&value))?);
    }
    if let Some(value) = interval {
        model.interval_seconds = Set(value);
    }
    if let Some(value) = status {
        model.status = Set(value);
        if value == RepoWatchStatus::Paused {
            // The checkout fence means an executing scan has already completed.
            // A merely claimed scan loses this durable token before it can enter
            // the checkout, so Pause never leaves hidden work running.
            model.scan_lease_owner = Set(None);
            model.scan_lease_expires_at_utc = Set(None);
            model.current_activity = Set(None);
        }
    }
    if let Some(value) = token {
        model.github_token = Set(value);
    }
    if let Some(value) = m.push_on_edit {
        model.push_on_edit = Set(value);
    }
    let updated = model.update(&st.db).await?;
    if retry_requested {
        sqlx::query(
            r#"UPDATE "RepoBindings"
                         SET next_scan_utc = clock_timestamp(), scan_outcome = 'NoChange',
                             blocked_commit_sha = NULL, scan_blocked_game_ids = '{}'
                       WHERE id = $1"#,
        )
        .bind(id)
        .execute(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }
    if !effective_push {
        sqlx::query(r#"DELETE FROM "RepoPushQueue" WHERE binding_id = $1"#)
            .bind(id)
            .execute(st.pg())
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    if retry_requested {
        return repo_binding::Entity::find_by_id(id)
            .one(&st.db)
            .await?
            .ok_or_else(|| AppError::not_found("Repo binding not found"));
    }
    Ok(updated)
}

/// Stop any active scan, then atomically detach retained games and remove the
/// binding/history. Challenge source identities remain available for audit.
pub(crate) async fn delete_repo_binding_record(st: &SharedState, id: i32) -> AppResult<bool> {
    let dest = std::path::PathBuf::from(&st.config.storage_root)
        .join("repos")
        .join(id.to_string());
    let checkout = crate::services::git_sync::lock_checkout_distributed(st.pg(), &dest).await?;
    let mut transaction = crate::utils::database::begin_sqlx_transaction(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let exists =
        sqlx::query_scalar::<_, i32>(r#"SELECT id FROM "RepoBindings" WHERE id = $1 FOR UPDATE"#)
            .bind(id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
            .is_some();
    if !exists {
        transaction
            .rollback()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    } else {
        sqlx::query(r#"UPDATE "Games" SET repo_binding_id = NULL WHERE repo_binding_id = $1"#)
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        sqlx::query(r#"DELETE FROM "RepoBindingScans" WHERE binding_id = $1"#)
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        sqlx::query(r#"DELETE FROM "RepoBindings" WHERE id = $1"#)
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }

    // Keep the checkout fence through filesystem cleanup. Cleanup also runs
    // when the row is already gone so a retry can finish after a prior
    // post-commit filesystem error.
    let cleanup = remove_repo_checkout(&dest).await;
    drop(checkout);
    cleanup?;
    Ok(exists)
}

/// Refresh repository identity without allowing a scan to mutate a game whose
/// multi-stage hard deletion has already committed. The game advisory lock is
/// acquired before the raw row lock, matching every other game mutation.
pub(crate) async fn update_bound_game_manifest_path(
    db: &sea_orm::DatabaseConnection,
    game_id: i32,
    manifest_rel: &str,
) -> AppResult<()> {
    let mut control = crate::services::ad_engine::acquire_ad_game_lock(db, game_id).await?;
    let result = async {
        let deletion_pending: Option<bool> =
            sqlx::query_scalar(r#"SELECT deletion_pending FROM "Games" WHERE id = $1 FOR UPDATE"#)
                .bind(game_id)
                .fetch_optional(&mut **control.transaction_mut())
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
        match deletion_pending {
            Some(false) => {}
            Some(true) => return Err(AppError::conflict("Game is being deleted")),
            None => return Err(AppError::not_found("Game not found")),
        }
        sqlx::query(r#"UPDATE "Games" SET event_manifest_path = $2 WHERE id = $1"#)
            .bind(game_id)
            .bind(manifest_rel)
            .execute(&mut **control.transaction_mut())
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        Ok(())
    }
    .await;
    if result.is_ok() {
        control
            .release()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn repo_checkout_removal_is_recursive_and_retry_safe() {
        let root = std::env::temp_dir().join(format!(
            "rsctf-repo-binding-delete-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let checkout = root.join("repos").join("42");
        let nested = checkout.join(".git").join("objects");
        tokio::fs::create_dir_all(&nested).await.unwrap();
        tokio::fs::write(nested.join("sentinel"), b"checkout")
            .await
            .unwrap();

        remove_repo_checkout(&checkout).await.unwrap();
        assert!(!tokio::fs::try_exists(&checkout).await.unwrap());
        remove_repo_checkout(&checkout).await.unwrap();

        let _ = tokio::fs::remove_dir_all(root).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn repo_checkout_removal_does_not_follow_symlinks() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!(
            "rsctf-repo-binding-symlink-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let checkout_parent = root.join("repos");
        let checkout = checkout_parent.join("42");
        let external = root.join("external");
        tokio::fs::create_dir_all(&checkout_parent).await.unwrap();
        tokio::fs::create_dir_all(&external).await.unwrap();
        tokio::fs::write(external.join("sentinel"), b"keep")
            .await
            .unwrap();
        symlink(&external, &checkout).unwrap();

        remove_repo_checkout(&checkout).await.unwrap();

        assert!(!tokio::fs::try_exists(&checkout).await.unwrap());
        assert!(tokio::fs::try_exists(external.join("sentinel"))
            .await
            .unwrap());
        let _ = tokio::fs::remove_dir_all(root).await;
    }
}
