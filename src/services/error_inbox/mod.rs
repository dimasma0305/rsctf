//! Best-effort, bounded operational diagnostics. Never accept arbitrary automatic text.
#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod capture;
pub(crate) mod challenge;
pub(crate) mod store;
#[cfg(test)]
mod tests;
pub(crate) mod trace;
mod ui_traces;
mod writer;

use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Mutex,
};
use tokio::sync::mpsc;
use uuid::Uuid;
pub use writer::start;

pub static DROPPED: AtomicU64 = AtomicU64::new(0);
pub static CAPTURED: AtomicU64 = AtomicU64::new(0);
pub static CLIENT_ERRORS: AtomicU64 = AtomicU64::new(0);
const CAPACITY: usize = 256;
const CONFIG_COOLDOWN_MS: i64 = 15 * 60 * 1000;
type ConfigurationKey = (i32, i32, &'static str);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Context {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) trace: Option<trace::Trace>,
    pub request_id: Option<Uuid>,
    pub operation_id: Option<Uuid>,
    pub job_id: Option<Uuid>,
    pub worker_id: Option<Uuid>,
    pub binding_id: Option<i32>,
    pub game_id: Option<i32>,
    pub challenge_id: Option<i32>,
    pub lifecycle_phase: Option<crate::utils::error::ContainerRuntimePhase>,
    pub browser: Option<Browser>,
    pub os: Option<Os>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_kind: Option<AssetKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_origin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hashed_static_asset: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension_origin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_release: Option<DocumentRelease>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_before_release: Option<bool>,
    #[serde(default)]
    pub frames: Vec<Frame>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Frame {
    pub line: u32,
    pub column: u32,
    // Lookup key only. Never retain an arbitrary browser-supplied identifier.
    #[serde(skip_serializing)]
    pub(crate) asset_id: Option<String>,
    // Only the writer can populate this field from the private release index.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    source: Option<ui_traces::Source>,
}

impl Frame {
    pub(crate) fn valid(&self) -> bool {
        self.line <= 10_000_000
            && self.column <= 10_000_000
            && self.asset_id.as_ref().is_none_or(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Browser {
    Chromium,
    Firefox,
    Safari,
    Other,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Os {
    Windows,
    Mac,
    Linux,
    Android,
    Ios,
    Other,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum BrowserCode {
    ReactFailure,
    ScriptFailure,
    RuntimeScriptFailure,
    DynamicChunkFailure,
    AssetLoadFailure,
    UnhandledRejection,
    NetworkFailure,
    GatewayFailure,
    UserReportedFailure,
}
impl BrowserCode {
    pub fn name(self) -> &'static str {
        match self {
            Self::ReactFailure => "ReactFailure",
            Self::ScriptFailure => "ScriptFailure",
            Self::RuntimeScriptFailure => "RuntimeScriptFailure",
            Self::DynamicChunkFailure => "DynamicChunkFailure",
            Self::AssetLoadFailure => "AssetLoadFailure",
            Self::UnhandledRejection => "UnhandledRejection",
            Self::NetworkFailure => "NetworkFailure",
            Self::GatewayFailure => "GatewayFailure",
            Self::UserReportedFailure => "UserReportedFailure",
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum BrowserRoute {
    Account,
    Game,
    Admin,
    Challenge,
    Team,
    Other,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    Script,
    Style,
    Image,
    Font,
    Other,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum DocumentRelease {
    Previous,
    Current,
    Newer,
    DifferentBuild,
    Unknown,
}

/// Compare the release embedded in the loaded document with the receiving
/// replica. Never transmit client timestamps or rely on synchronized clocks.
pub(crate) fn document_release(version: Option<&str>, sha: Option<&str>) -> DocumentRelease {
    fn parts(value: &str) -> Option<[u16; 3]> {
        let mut parts = value.split('.');
        Some([
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        ])
    }
    let (Some(version), Some(current)) = (version.and_then(parts), parts(release())) else {
        return DocumentRelease::Unknown;
    };
    match version.cmp(&current) {
        std::cmp::Ordering::Less => DocumentRelease::Previous,
        std::cmp::Ordering::Greater => DocumentRelease::Newer,
        std::cmp::Ordering::Equal
            if git_sha().len() == 40
                && sha.is_some_and(|id| !id.eq_ignore_ascii_case(git_sha())) =>
        {
            DocumentRelease::DifferentBuild
        }
        _ => DocumentRelease::Current,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserReport {
    pub release: Option<String>,
    pub git_sha: Option<String>,
    pub code: BrowserCode,
    pub route: BrowserRoute,
    pub browser: Browser,
    pub os: Os,
    pub document_before_release: Option<bool>,
    pub asset_kind: Option<AssetKind>,
    pub same_origin: Option<bool>,
    pub hashed_static_asset: Option<bool>,
    pub extension_origin: Option<bool>,
    #[serde(default)]
    pub frames: Vec<Frame>,
}
impl BrowserRoute {
    pub fn template(self) -> &'static str {
        match self {
            Self::Account => "/account/*",
            Self::Game => "/games/{id}/*",
            Self::Admin => "/admin/*",
            Self::Challenge => "/challenges/*",
            Self::Team => "/teams",
            Self::Other => "<browser>",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub release: String,
    pub git_sha: String,
    pub id: Uuid,
    pub source: &'static str,
    pub code: &'static str,
    pub route: String,
    pub location: String,
    pub session_hash: Option<String>,
    pub context: Context,
}
impl Event {
    pub(crate) fn new(source: &'static str, code: &'static str) -> Self {
        Self {
            release: release().into(),
            git_sha: git_sha().into(),
            id: Uuid::new_v4(),
            source,
            code,
            route: String::new(),
            location: String::new(),
            session_hash: None,
            context: Context::default(),
        }
    }
    fn fingerprint(&self) -> String {
        crate::utils::codec::sha256_str(&format!(
            "{}\0{}\0{}\0{}",
            self.source, self.code, self.route, self.location
        ))
    }
}

/// Fixed buckets bound admission memory independently of distinct sessions.
/// Collisions conservatively share quota. No tokens, IPs or raw account IDs are retained.
pub struct Queue {
    configuration: Mutex<std::collections::HashMap<ConfigurationKey, i64>>,
    sender: mpsc::Sender<Event>,
    receiver: Mutex<Option<mpsc::Receiver<Event>>>,
    minute: [AtomicU64; 257],
}
impl Default for Queue {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel(CAPACITY);
        Self {
            configuration: Mutex::default(),
            sender,
            receiver: Mutex::new(Some(receiver)),
            minute: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}
fn admit(counter: &AtomicU64, limit: u64, minute: u64) -> bool {
    counter
        .fetch_update(Relaxed, Relaxed, |old| {
            let count = if old >> 16 == minute { old & 0xffff } else { 0 };
            (count < limit).then_some((minute << 16) | (count + 1))
        })
        .is_ok()
}
impl Queue {
    /// Coalesce only deterministic configuration problems. Never spend the
    /// ordinary queue budget on every team, round, or discovery tick.
    pub(crate) fn configuration_failure(&self, code: &'static str, game: i32, challenge: i32) {
        let now = chrono::Utc::now().timestamp_millis();
        let key = (game, challenge, code);
        let mut recent = self.configuration.lock().unwrap_or_else(|e| e.into_inner());
        if recent.get(&key).is_some_and(|until| *until > now) {
            return;
        }
        let mut event = Event::new("Configuration", code);
        event.location = format!("Game #{game} · Challenge #{challenge}");
        event.context.game_id = Some(game);
        event.context.challenge_id = Some(challenge);
        if self.send(event) {
            if recent.len() >= 1024 {
                recent.retain(|_, until| *until > now);
            }
            if recent.len() < 1024 {
                recent.insert(key, now + CONFIG_COOLDOWN_MS);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn test_receiver(&self) -> Option<mpsc::Receiver<Event>> {
        self.receiver
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }
    pub(crate) fn admission(&self, session: Option<&str>) -> bool {
        let minute = chrono::Utc::now().timestamp().max(0) as u64 / 60;
        let global = admit(&self.minute[256], 600, minute);
        let session_ok = session.is_none_or(|s| {
            let bucket = s
                .bytes()
                .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize))
                % 256;
            admit(&self.minute[bucket], 20, minute)
        });
        global && session_ok
    }
    pub(crate) fn send(&self, event: Event) -> bool {
        if !self.admission(event.session_hash.as_deref()) || self.sender.try_send(event).is_err() {
            DROPPED.fetch_add(1, Relaxed);
            false
        } else {
            CAPTURED.fetch_add(1, Relaxed);
            true
        }
    }
}

pub(crate) fn session_hash(headers: &axum::http::HeaderMap, secret: &str) -> Option<String> {
    use hmac::{Hmac, KeyInit, Mac};
    let id = Uuid::parse_str(headers.get("x-rsctf-error-session")?.to_str().ok()?).ok()?;
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).ok()?;
    mac.update(b"rsctf-error-session\0");
    mac.update(id.as_bytes());
    Some(hex::encode(mac.finalize().into_bytes()))
}

pub(crate) fn release() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
pub(crate) fn git_sha() -> &'static str {
    option_env!("RSCTF_GIT_SHA").unwrap_or("unknown")
}
