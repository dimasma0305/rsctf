//! Retain only flat, fingerprinted Vite output. The HTML shell and all mutable
//! public files always belong to the serving replica.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use anyhow::{bail, ensure, Result};
use axum::{
    extract::{Extension, Path as Param, Request},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tower_http::services::ServeFile;

#[cfg(test)]
mod tests;

const MARKER: &str = ".rsctf-assets-v1";
const RETIRED: &str = ".retired";
const MAX_FILES: usize = 4096;
const MAX_FILE: u64 = 64 << 20;
const MAX_RELEASES: usize = 12;

#[derive(Clone, Copy)]
struct Limits {
    grace: Duration,
    releases: usize,
    bytes: u64,
}

impl Limits {
    fn from_env() -> Result<Self> {
        fn setting(name: &str, default: u64, low: u64, high: u64) -> Result<u64> {
            let value = match std::env::var(name) {
                Ok(value) => value.parse::<u64>()?,
                Err(std::env::VarError::NotPresent) => default,
                Err(e) => return Err(e.into()),
            };
            ensure!(
                (low..=high).contains(&value),
                "{name} must be in {low}..={high}"
            );
            Ok(value)
        }
        Ok(Self {
            grace: Duration::from_secs(setting("RSCTF_ASSET_GRACE_SECONDS", 86400, 60, 2592000)?),
            releases: setting("RSCTF_ASSET_RELEASES", 3, 2, MAX_RELEASES as u64)? as usize,
            bytes: setting("RSCTF_ASSET_BUDGET_MIB", 256, 1, 4096)? << 20,
        })
    }
}

fn hashed(name: &str) -> bool {
    if name.len() > 180
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return false;
    }
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    // The i18n manifest emits <locale>.<sha256 prefix>.json outside
    // Rolldown's output templates. Keep unrelated JSON out of the cache.
    if ext == "json" {
        return stem.rsplit_once('.').is_some_and(|(locale, hash)| {
            (2..=35).contains(&locale.len())
                && locale
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
                && hash.len() == 8
                && hash.bytes().all(|b| b.is_ascii_hexdigit())
        });
    }
    if !matches!(
        ext,
        "js" | "mjs"
            | "css"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "eot"
            | "png"
            | "webp"
            | "avif"
            | "jpg"
            | "jpeg"
            | "svg"
            | "gif"
            | "ico"
            | "wasm"
            | "mp3"
            | "ogg"
            | "webm"
            | "mp4"
            | "wav"
    ) {
        return false;
    }
    // Vite emits [hash], [name].[hash] and worker-[hash].
    let hash = if stem.len() == 8 {
        stem
    } else if stem.len() > 9 && matches!(stem.as_bytes()[stem.len() - 9], b'.' | b'-') {
        &stem[stem.len() - 8..]
    } else {
        return false;
    };
    hash.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

type Manifest = BTreeMap<String, (u64, String)>;

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn check_dir(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "Expected an asset directory"
    );
    Ok(())
}

fn regular(path: &Path, max: u64) -> Result<u64> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= max,
        "Invalid frontend asset"
    );
    Ok(meta.len())
}

fn sources(source: &Path) -> Result<Manifest> {
    check_dir(source)?;
    let mut assets = Manifest::new();
    for file in fs::read_dir(source)? {
        let file = file?;
        let name = file.file_name().to_string_lossy().into_owned();
        if !hashed(&name) {
            continue;
        }
        let size = regular(&file.path(), MAX_FILE)?;
        ensure!(assets.len() < MAX_FILES, "Too many frontend assets");
        assets.insert(name, (size, digest(&fs::read(file.path())?)));
    }
    ensure!(!assets.is_empty(), "No hashed frontend assets to retain");
    Ok(assets)
}

fn manifest(dir: &Path) -> Result<Manifest> {
    check_dir(dir)?;
    let marker = dir.join(MARKER);
    regular(&marker, 2 << 20)?;
    let bytes = fs::read(marker)?;
    let id = digest(&bytes);
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    ensure!(
        name == format!("release-{id}") || name == format!("stage-{id}"),
        "Foreign asset directory"
    );
    let files: Manifest = serde_json::from_slice(&bytes)?;
    ensure!(
        !files.is_empty()
            && files.len() <= MAX_FILES
            && files
                .iter()
                .all(|(n, (size, hash))| hashed(n) && *size <= MAX_FILE && hash.len() == 64),
        "Invalid asset manifest"
    );
    Ok(files)
}

fn valid_dir_name(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn owned_entries(dir: &Path, files: &Manifest) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name().to_string_lossy().into_owned();
        ensure!(
            item.file_type()?.is_file()
                && (name == MARKER || name == RETIRED || files.contains_key(&name)),
            "Foreign content in release directory"
        );
    }
    Ok(())
}

/// Never recurse into a tree or remove a path absent from the verified manifest.
fn remove(dir: &Path, files: &Manifest) -> Result<()> {
    owned_entries(dir, files)?;
    for name in files.keys().map(String::as_str).chain([RETIRED, MARKER]) {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    fs::remove_dir(dir)?;
    Ok(())
}

struct Active {
    root: PathBuf,
    source: PathBuf,
    published: SystemTime,
    _lease: File,
    limits: Limits,
}

fn fence(root: &Path) -> Result<File> {
    check_dir(root)?;
    let path = root.join(".publish.lock");
    match path.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_file() && meta.len() == 0, "Invalid asset lock"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn size(files: &Manifest) -> u64 {
    files.values().map(|(size, _)| *size).sum()
}

/// The exclusive catalogue fence is held during both admission and collection.
/// A shared lock on the marker lasts until the last serving process exits.
/// Grace begins when the last replica is first observed to have retired.
fn collect(root: &Path, limits: Limits, incoming: Option<(&Path, &Manifest)>) -> Result<()> {
    let (mut used, mut count) = (0u64, 0usize);
    let mut retired = Vec::new();
    let mut exists = false;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let dir = entry.path();
        if valid_dir_name(&name, "stage-") {
            if let Ok(files) = manifest(&dir) {
                remove(&dir, &files)?;
            }
            continue;
        }
        if !valid_dir_name(&name, "release-") {
            continue;
        }
        let files = manifest(&dir)?;
        owned_entries(&dir, &files)?;
        let lease = File::options()
            .read(true)
            .write(true)
            .open(dir.join(MARKER))?;
        count += 1;
        used += size(&files);
        if let Some((path, source)) = incoming {
            for (file, info) in &files {
                ensure!(
                    source.get(file).is_none_or(|new| new == info),
                    "Conflicting hashed frontend asset"
                );
            }
            if path == dir {
                exists = true;
                for (file, (len, hash)) in &files {
                    let asset = dir.join(file);
                    ensure!(
                        regular(&asset, MAX_FILE)? == *len && digest(&fs::read(asset)?) == *hash,
                        "Corrupt retained asset"
                    );
                }
                continue;
            }
        }
        match lease.try_lock() {
            Err(TryLockError::WouldBlock) => continue,
            Err(TryLockError::Error(e)) => return Err(e.into()),
            Ok(()) => {}
        }
        let stamp = dir.join(RETIRED);
        if !stamp.try_exists()? {
            File::create_new(&stamp)?;
        }
        let at = stamp.symlink_metadata()?.modified()?;
        retired.push((at, dir, files, lease));
    }
    if let Some((_, files)) = incoming.filter(|_| !exists) {
        used += size(files);
        count += 1;
    }
    retired.sort_by_key(|r| r.0);
    let now = SystemTime::now();
    let over = |count, used| count > limits.releases || used > limits.bytes;
    let mut prune = 0;
    for (at, _, files, _) in &retired {
        if !over(count, used) && now.duration_since(*at).unwrap_or_default() < limits.grace {
            break;
        }
        used -= size(files);
        count -= 1;
        prune += 1;
    }
    ensure!(
        !over(count, used),
        "Live web releases exceed frontend retention limits"
    );
    for (_, dir, files, _lease) in retired.into_iter().take(prune) {
        remove(&dir, &files)?;
    }
    Ok(())
}

fn publish(root: &Path, source: &Path, limits: Limits) -> Result<Active> {
    let files = sources(source)?;
    ensure!(
        size(&files) <= limits.bytes,
        "Frontend release exceeds RSCTF_ASSET_BUDGET_MIB"
    );
    let bytes = serde_json::to_vec(&files)?;
    let id = digest(&bytes);
    let dir = root.join(format!("release-{id}"));
    fs::create_dir_all(root)?;
    let _guard = fence(root)?;
    collect(root, limits, Some((&dir, &files)))?;
    if !dir.try_exists()? {
        let temp = root.join(format!("stage-{id}"));
        fs::create_dir(&temp)?;
        let staged = (|| -> Result<()> {
            fs::write(temp.join(MARKER), &bytes)?;
            for (name, (len, hash)) in &files {
                let asset = fs::read(source.join(name))?;
                ensure!(
                    asset.len() as u64 == *len && digest(&asset) == *hash,
                    "Frontend source changed"
                );
                fs::write(temp.join(name), asset)?;
            }
            fs::rename(&temp, &dir)?;
            Ok(())
        })();
        if let Err(e) = staged {
            let _ = remove(&temp, &files);
            return Err(e);
        }
    }
    let lease = File::open(dir.join(MARKER))?;
    lease.lock_shared()?;
    if dir.join(RETIRED).try_exists()? {
        fs::remove_file(dir.join(RETIRED))?;
    }
    Ok(Active {
        root: root.to_owned(),
        source: source.to_owned(),
        published: lease.metadata()?.modified()?,
        _lease: lease,
        limits,
    })
}

impl Active {
    fn sweep(&self) -> Result<()> {
        let _guard = fence(&self.root)?;
        collect(&self.root, self.limits, None)
    }

    fn previous(&self, name: &str) -> Result<Option<PathBuf>> {
        let mut releases = 0usize;
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if !valid_dir_name(&entry.file_name().to_string_lossy(), "release-") {
                continue;
            }
            releases += 1;
            if releases > MAX_RELEASES {
                bail!("Invalid release inventory");
            }
            let dir = entry.path();
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let path = dir.join(name);
            if !path.try_exists()? {
                continue;
            }
            let Ok(files) = manifest(&dir) else {
                continue;
            };
            if let Some((len, _)) = files.get(name) {
                if regular(&path, MAX_FILE)? == *len {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }
}

#[derive(Clone)]
pub struct Retention(Arc<Active>);

impl Retention {
    pub(crate) fn age(&self) -> Option<HeaderValue> {
        let millis = self.0.published.elapsed().ok()?.as_millis();
        HeaderValue::from_str(&millis.to_string()).ok()
    }
}

pub async fn prepare(storage_root: &str) -> Result<Option<Retention>> {
    let source = super::static_dir().join("static");
    if !source.is_dir() {
        return Ok(None);
    }
    let root = Path::new(storage_root).join(".rsctf-frontend-v1");
    let limits = Limits::from_env()?;
    let active = tokio::task::spawn_blocking(move || {
        let previous = std::env::var_os("RSCTF_PREVIOUS_STATIC_DIR")
            .map(|path| publish(&root, Path::new(&path), limits))
            .transpose()?;
        let current = publish(&root, &source, limits)?;
        drop(previous);
        current.sweep()?;
        Ok::<_, anyhow::Error>(Arc::new(current))
    })
    .await??;
    let weak = Arc::downgrade(&active);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let Some(active) = weak.upgrade() else {
                break;
            };
            if !matches!(
                tokio::task::spawn_blocking(move || active.sweep()).await,
                Ok(Ok(()))
            ) {
                tracing::warn!("frontend retention cleanup deferred");
            }
        }
    });
    Ok(Some(Retention(active)))
}

pub(super) async fn serve(
    Param(name): Param<String>,
    retained: Option<Extension<Retention>>,
    request: Request,
) -> Response {
    if !hashed(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mut path = retained
        .as_ref()
        .map_or_else(
            || super::static_dir().join("static"),
            |Extension(Retention(store))| store.source.clone(),
        )
        .join(&name);
    if !tokio::fs::symlink_metadata(&path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        let Some(Extension(Retention(store))) = retained else {
            return StatusCode::NOT_FOUND.into_response();
        };
        path = match tokio::task::spawn_blocking(move || store.previous(&name)).await {
            Ok(Ok(Some(path))) => path,
            Ok(Ok(None)) => return StatusCode::NOT_FOUND.into_response(),
            _ => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    }
    let Ok(file) = ServeFile::new(path).try_call(request).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = file.into_response();
    if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    }
    response
}
