//! Clone, validate, and publish one immutable checkout generation.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::git_sync::limits::{measure_tree, CheckoutLimits};

#[path = "git_workspace.rs"]
pub(super) mod workspace;

tokio::task_local! {
    pub(super) static CANCEL: tokio_util::sync::CancellationToken;
    pub(super) static WRITER_FD: i32;
}

pub(super) fn check_cancelled() -> AppResult<()> {
    if CANCEL
        .try_with(|token| token.is_cancelled())
        .unwrap_or(false)
    {
        return Err(AppError::unavailable(
            "repository synchronization cancelled; previous checkout preserved",
        ));
    }
    Ok(())
}

pub(super) async fn synchronize(
    url: &str,
    reference: Option<&str>,
    expected: Option<&str>,
    lease: Arc<CheckoutLease>,
) -> AppResult<()> {
    let dest = &lease.key;
    // Retire the previous reservation before another synchronization under the
    // same guard; abandoned crash workspaces are reclaimed under this fence.
    let previous = lease
        .reservation
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(previous) = previous {
        previous.cleanup().await?;
    }
    workspace::cleanup(dest).await?;
    let limits = CheckoutLimits::configured()?;
    let transport = resolve_git_transport(url).await?;
    let clean_url = url_without_credentials(url)?;
    let target = refs::resolve_target(url, &transport, reference).await?;
    if expected.is_some_and(|expected| !expected.eq_ignore_ascii_case(&target.commit)) {
        return Err(AppError::conflict(
            "repository ref changed during synchronization; retry the scan",
        ));
    }
    check_cancelled()?;
    if dest.join(".git").is_dir()
        && head_sha(dest).await.is_ok_and(|head| head == target.commit)
        && run_git(dest, &["config", "--get", "remote.origin.url"])
            .await
            .is_ok_and(|url| url.trim() == clean_url)
        && run_git(dest, &["rev-parse", "--abbrev-ref", "HEAD"])
            .await
            .is_ok_and(|branch| branch.trim() == target.branch.as_deref().unwrap_or("HEAD"))
        && run_git(dest, &["status", "--porcelain", "--untracked-files=all"])
            .await
            .is_ok_and(|status| status.is_empty())
        && measure_tree(dest, limits).await.is_ok()
    {
        tracing::debug!(binding = ?dest.file_name(), "repository remote head unchanged");
        return Ok(());
    }
    let mut stage = workspace::Workspace::create(dest, limits).await?;
    #[cfg(test)]
    testing::pause("created").await;
    let mut failure_stage = "clone";
    let result = WRITER_FD.scope(stage.lease_fd()?, async {
        clone_target(url, &clean_url, &transport, &target, &stage.tree).await?;
        #[cfg(test)]
        testing::pause("cloned").await;
        check_cancelled()?;
        failure_stage = "validation";
        if head_sha(&stage.tree).await? != target.commit {
            return Err(AppError::conflict("repository ref changed during clone; previous checkout preserved"));
        }
        if !run_git(&stage.tree, &["status", "--porcelain", "--untracked-files=all"]).await?.is_empty() {
            return Err(AppError::bad_request("staged repository checkout is not clean"));
        }
        if run_git(&stage.tree, &["config", "--get", "remote.origin.url"]).await?.trim() != clean_url {
            return Err(AppError::bad_request("staged repository origin is not the credential-free configured URL"));
        }
        let usage = measure_tree(&stage.tree, limits).await?;
        validate_snapshot_links(&stage.tree).await?;
        let report = crate::services::git_sync::validation::validate_checkout_manifests(&stage.tree).await;
        if !report.is_valid() {
            let first = report.diagnostics.iter().find(|diagnostic| diagnostic.level == crate::services::git_sync::validation::RepositoryDiagnosticLevel::Error);
            // Parser errors may echo private YAML scalars: expose only the path.
            let path = first.map(|diagnostic| diagnostic.path.to_string_lossy().chars().take(240).collect::<String>()).unwrap_or_default();
            return Err(AppError::bad_request(format!("repository validation failed at {path}; validate the challenge/event manifest and its referenced files before retrying")));
        }
        check_cancelled()?;
        let live = measure_tree(dest, CheckoutLimits { content: u64::MAX, file: u64::MAX, metadata: u64::MAX }).await.unwrap_or_default();
        tracing::info!(binding = ?dest.file_name(), live_git_bytes = live.metadata,
            live_content_bytes = live.content, staged_git_bytes = usage.metadata,
            staged_content_bytes = usage.content, remaining_filesystem_bytes = workspace::free_bytes(&stage.root)?,
            "repository generation validated");
        Ok(())
    }).await;
    if let Err(error) = result {
        tracing::warn!(binding = ?dest.file_name(), failure_stage, "repository staging failed; live checkout preserved");
        stage.cleanup().await?;
        return Err(error);
    }
    #[cfg(test)]
    testing::pause("validated").await;
    if let Err(error) = check_cancelled() {
        stage.cleanup().await?;
        return Err(error);
    }
    if let Err(error) = stage.publish().await {
        tracing::warn!(binding = ?dest.file_name(), failure_stage = "publication", "repository publication failed");
        stage.cleanup().await?;
        return Err(error);
    }
    // Retain the reservation until readers have finished creating their snapshot
    // (or push-on-edit has finished). No Git objects remain in this wrapper.
    lease
        .reservation
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(stage);
    Ok(())
}

async fn clone_target(
    url: &str,
    clean_url: &str,
    transport: &GitTransportPolicy,
    target: &refs::Target,
    tree: &Path,
) -> AppResult<()> {
    // Clone writes exactly the supplied URL to config. Authentication is an
    // invocation-only URL rewrite, so even a killed clone never stores the PAT.
    let rewrite = format!("url.{url}.insteadOf={clean_url}");
    if let Some(branch) = &target.clone_ref {
        let path = tree
            .to_str()
            .ok_or_else(|| AppError::internal("repository path is not UTF-8"))?;
        let mut args = Vec::new();
        if url != clean_url {
            args.extend(["-c", &rewrite]);
        }
        args.extend([
            "clone",
            "--depth",
            "1",
            "--single-branch",
            "--no-tags",
            "--branch",
            branch,
            "--",
            clean_url,
            path,
        ]);
        run_git_with_transport(tree.parent(), transport, &args).await?;
    } else {
        // Git versions in supported distributions cannot clone an arbitrary SHA.
        // An empty staging repository plus one depth-one fetch has the same
        // bounded object set, without fetching the default branch first.
        tokio::fs::create_dir(tree)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        run_git(tree, &["init", "--quiet"]).await?;
        run_git(tree, &["config", "remote.origin.url", clean_url]).await?;
        let mut args = Vec::new();
        if url != clean_url {
            args.extend(["-c", &rewrite]);
        }
        args.extend([
            "fetch",
            "--depth",
            "1",
            "--no-tags",
            "--",
            clean_url,
            &target.commit,
        ]);
        run_git_with_transport(Some(tree), transport, &args).await?;
        run_git(tree, &["checkout", "--detach", "--force", "FETCH_HEAD"]).await?;
    }
    Ok(())
}

async fn validate_snapshot_links(root: &Path) -> AppResult<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        check_cancelled()?;
        let mut entries = tokio::fs::read_dir(current)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?
        {
            if entry.path() == root.join(".git") {
                continue;
            }
            let kind = entry
                .file_type()
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_symlink() {
                if tokio::fs::read_link(entry.path())
                    .await
                    .map_err(|_| AppError::bad_request("cannot read repository symbolic link"))?
                    .is_absolute()
                {
                    return Err(AppError::bad_request("repository symbolic links must be relative to survive checkout publication"));
                }
                let target = tokio::fs::canonicalize(entry.path()).await.map_err(|_| {
                    AppError::bad_request("repository contains a broken symbolic link")
                })?;
                if !target.starts_with(root) || target.starts_with(root.join(".git")) {
                    return Err(AppError::bad_request(
                        "repository symbolic link escapes the snapshot content",
                    ));
                }
            } else if !kind.is_file() {
                return Err(AppError::bad_request(
                    "repository contains an unsupported snapshot file type",
                ));
            }
        }
    }
    Ok(())
}
