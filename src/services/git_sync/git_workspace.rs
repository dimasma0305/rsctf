//! Owned sibling workspaces, filesystem reservations, and crash reclamation.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::services::git_sync::limits::CheckoutLimits;
use crate::utils::error::{AppError, AppResult};

const PREFIX: &str = ".rsctf-sync-";
const MAX_WORKSPACES: usize = 4096;
pub(super) const RESERVE: u64 = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Owner {
    version: u32,
    checkout: PathBuf,
    id: uuid::Uuid,
    reserved_bytes: u64,
}

pub(in super::super) struct Workspace {
    pub root: PathBuf,
    pub tree: PathBuf,
    checkout: PathBuf,
    lease: Option<File>,
}

fn io(error: impl std::fmt::Display) -> AppError {
    AppError::internal(format!("repository workspace I/O failed: {error}"))
}

fn lock(path: &Path, create: bool) -> AppResult<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(AppError::internal(
            "repository workspace lock is not a regular file",
        ));
    }
    // Close-only release is deliberate: Git inherits this open file description.
    // An explicit LOCK_UN would release the child's writer lease as well.
    // SAFETY: this is an owned regular-file descriptor and a nonblocking lock.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(AppError::conflict(
            "repository disk reservation or cleanup is busy; retry later",
        ));
    }
    Ok(file)
}

pub(in super::super) fn free_bytes(path: &Path) -> AppResult<u64> {
    let stats = nix::sys::statvfs::statvfs(path).map_err(io)?;
    Ok(stats
        .blocks_available()
        .saturating_mul(stats.fragment_size()))
}

pub(in super::super) fn require_space(
    available: u64,
    reserved: u64,
    requested: u64,
) -> AppResult<()> {
    let required = reserved.saturating_add(requested).saturating_add(RESERVE);
    if available < required {
        return Err(AppError::unavailable(format!(
            "repository staging needs {required} free bytes including active reservations and a {RESERVE}-byte safety reserve; filesystem has {available} free bytes; free disk space or reduce repository budgets before retrying"
        )));
    }
    Ok(())
}

fn directory(path: &Path) -> AppResult<()> {
    let metadata = std::fs::symlink_metadata(path).map_err(io)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(AppError::internal(
            "repository workspace must be a real directory",
        ));
    }
    Ok(())
}

fn owner(root: &Path) -> Option<Owner> {
    use std::io::Read;
    directory(root).ok()?;
    let directory_meta = std::fs::symlink_metadata(root).ok()?;
    if directory_meta.uid() != nix::unistd::geteuid().as_raw() || directory_meta.mode() & 0o077 != 0
    {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(root.join("owner.json"))
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file()
        || meta.len() > 4096
        || meta.uid() != directory_meta.uid()
        || meta.mode() & 0o077 != 0
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes).ok()?;
    let owner: Owner = serde_json::from_slice(&bytes).ok()?;
    let name = format!("{PREFIX}{}", owner.id.simple());
    if owner.version != 1
        || root.file_name()?.to_str()? != name
        || owner.checkout.parent() != root.parent()
        || !owner.checkout.is_absolute()
        || owner.checkout.file_name()?.to_str()?.starts_with('.')
    {
        return None;
    }
    Some(owner)
}

fn workspaces(parent: &Path) -> AppResult<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for (count, entry) in std::fs::read_dir(parent).map_err(io)?.enumerate() {
        if count >= MAX_WORKSPACES {
            return Err(AppError::unavailable("repository root has too many entries for bounded cleanup; inspect managed workspaces"));
        }
        let entry = entry.map_err(io)?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(PREFIX))
        {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

fn remove_owned(root: &Path, checkout: &Path) -> AppResult<()> {
    let Some(identity) = owner(root) else {
        return Ok(());
    };
    if identity.checkout != checkout {
        return Ok(());
    }
    let _lease = lock(&root.join("lease"), false)?;
    // remove_dir_all removes symlinks themselves, never their targets. The
    // service-owned wrapper and marker are outside the untrusted Git tree.
    std::fs::remove_dir_all(root).map_err(io)?;
    tracing::info!(binding = ?checkout.file_name(), cleanup = "removed", "repository workspace cleanup");
    Ok(())
}

pub(in super::super) async fn cleanup(checkout: &Path) -> AppResult<()> {
    let checkout = checkout.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let Some(parent) = checkout.parent().filter(|path| path.exists()) else {
            return Ok(());
        };
        directory(parent)?;
        for root in workspaces(parent)? {
            remove_owned(&root, &checkout)?;
        }
        Ok(())
    })
    .await
    .map_err(io)?
}

pub(in super::super) async fn abandoned_checkouts(parent: &Path) -> AppResult<Vec<PathBuf>> {
    let parent = parent.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if !parent.exists() {
            return Ok(Vec::new());
        }
        let parent = std::fs::canonicalize(parent).map_err(io)?;
        let mut checkouts = std::collections::BTreeSet::new();
        for root in workspaces(&parent)? {
            if let Some(owner) = owner(&root) {
                checkouts.insert(owner.checkout);
            }
        }
        Ok(checkouts.into_iter().collect())
    })
    .await
    .map_err(io)?
}

impl Workspace {
    async fn quiesce(&mut self) -> AppResult<()> {
        drop(self.lease.take());
        // SIGKILL delivery to a helper can trail the direct child's wait result.
        // Bound that drain; never publish or remove files under a live writer.
        for attempt in 0..40 {
            match lock(&self.root.join("lease"), false) {
                Ok(lease) => {
                    self.lease = Some(lease);
                    return Ok(());
                }
                Err(AppError::Conflict(_)) if attempt < 39 => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                Err(error) => return Err(error),
            }
        }
        Err(AppError::unavailable("repository writer did not stop within the bounded drain; workspace retained for recovery"))
    }

    pub(in super::super) async fn cleanup(mut self) -> AppResult<()> {
        self.quiesce().await?;
        drop(self.lease.take());
        let root = std::mem::take(&mut self.root);
        let checkout = self.checkout.clone();
        tokio::task::spawn_blocking(move || remove_owned(&root, &checkout))
            .await
            .map_err(io)?
    }
    pub(super) async fn create(checkout: &Path, limits: CheckoutLimits) -> AppResult<Self> {
        let checkout = checkout.to_path_buf();
        #[cfg(test)]
        let available_override = super::super::testing::CONFIG
            .try_with(|config| config.available)
            .unwrap_or_default();
        tokio::task::spawn_blocking(move || {
            let parent = checkout
                .parent()
                .ok_or_else(|| io("checkout has no parent"))?;
            std::fs::create_dir_all(parent).map_err(io)?;
            directory(parent)?;
            let _capacity = lock(&parent.join(".rsctf-sync-capacity.lock"), true)?;
            let reserved = workspaces(parent)?
                .iter()
                .filter_map(|path| owner(path))
                .fold(0u64, |total, owner| {
                    total.saturating_add(owner.reserved_bytes)
                });
            // Includes the immutable scan snapshot made before releasing the
            // checkout fence. The old live tree already consumes filesystem space.
            let requested = limits
                .content
                .saturating_mul(2)
                .saturating_add(limits.metadata);
            let available = free_bytes(parent)?;
            #[cfg(test)]
            let available = available_override.unwrap_or(available);
            require_space(available, reserved, requested).inspect_err(|_| {
                tracing::warn!(binding = ?checkout.file_name(), failure_stage = "preflight", remaining_filesystem_bytes = available, "repository staging admission rejected");
            })?;
            let identity = Owner {
                version: 1,
                checkout: checkout.clone(),
                id: uuid::Uuid::new_v4(),
                reserved_bytes: requested,
            };
            let root = parent.join(format!("{PREFIX}{}", identity.id.simple()));
            std::fs::create_dir(&root).map_err(io)?;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).map_err(io)?;
            let initialized = (|| {
                use std::io::Write;
                let lease = lock(&root.join("lease"), true)?;
                let bytes = serde_json::to_vec(&identity).map_err(io)?;
                let mut marker = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(root.join("owner.json"))
                    .map_err(io)?;
                marker.write_all(&bytes).map_err(io)?;
                marker.sync_all().map_err(io)?;
                File::open(&root).map_err(io)?.sync_all().map_err(io)?;
                Ok::<_, AppError>(lease)
            })();
            let lease = match initialized {
                Ok(lease) => lease,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&root);
                    return Err(error);
                }
            };
            tracing::info!(binding = ?checkout.file_name(), remaining_filesystem_bytes = available,
                reserved_bytes = requested, "repository staging preflight");
            Ok(Self {
                tree: root.join("tree"),
                root,
                checkout,
                lease: Some(lease),
            })
        })
        .await
        .map_err(io)?
    }

    pub(super) fn lease_fd(&self) -> AppResult<i32> {
        self.lease
            .as_ref()
            .map(|lease| lease.as_raw_fd())
            .ok_or_else(|| io("workspace lease missing"))
    }

    pub(super) async fn publish(&mut self) -> AppResult<()> {
        // Prove no surviving child still holds the inherited writer lease.
        self.quiesce().await?;
        let tree = self.tree.clone();
        let checkout = self.checkout.clone();
        tokio::task::spawn_blocking(move || {
            directory(&tree)?;
            if std::fs::symlink_metadata(&checkout).is_ok() {
                directory(&checkout)?;
                #[cfg(target_os = "linux")]
                {
                    use std::os::unix::ffi::OsStrExt;
                    let from = std::ffi::CString::new(tree.as_os_str().as_bytes()).map_err(io)?;
                    let to = std::ffi::CString::new(checkout.as_os_str().as_bytes()).map_err(io)?;
                    // SAFETY: both C strings remain alive, both paths are owned
                    // real directories on the same filesystem under the fence.
                    let result = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_EXCHANGE) };
                    if result != 0 { return Err(AppError::unavailable("repository filesystem must support atomic directory exchange; previous checkout was preserved")); }
                }
                #[cfg(not(target_os = "linux"))]
                return Err(AppError::unavailable("atomic repository replacement requires Linux renameat2 support"));
            } else {
                std::fs::rename(&tree, &checkout).map_err(io)?;
            }
            if let Some(parent) = checkout.parent() {
                if File::open(parent).and_then(|file| file.sync_all()).is_err() {
                    tracing::warn!(binding = ?checkout.file_name(), failure_stage = "durability", "repository published but parent fsync failed");
                }
            }
            // Every path-based reader holds the checkout fence, or has copied
            // an immutable snapshot. The exchanged old tree has no readers.
            if tree.exists() && std::fs::remove_dir_all(&tree).is_err() {
                tracing::warn!(binding = ?checkout.file_name(), cleanup = "deferred", "repository published; retired tree cleanup will retry under its ownership marker");
            }
            Ok(())
        }).await.map_err(io)?
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if self.root.as_os_str().is_empty() {
            return;
        }
        drop(self.lease.take());
        let root = self.root.clone();
        let checkout = self.checkout.clone();
        let remove = move || {
            if let Err(error) = remove_owned(&root, &checkout) {
                tracing::warn!(binding = ?checkout.file_name(), cleanup = "deferred", %error, "repository workspace cleanup");
            }
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn_blocking(remove);
        } else {
            remove();
        }
    }
}

#[cfg(test)]
#[path = "git_workspace_tests.rs"]
mod tests;
