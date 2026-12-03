//! A&D SSH bastion. A Toolkit key and a challenge ID authenticate access to
//! the team's local, worker, or BYOC terminal.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bollard::exec::{CreateExecOptions, ResizeExecOptions, StartExecResults};
use bollard::Docker;
use futures::StreamExt;
use russh::keys::ssh_key::private::{Ed25519Keypair, KeypairData};
use russh::keys::{HashAlg, PrivateKey};
use russh::server::{Auth, Handler, Msg, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, Disconnect, MethodKind, MethodSet};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::app_state::SharedState;
use crate::models::data::{ad_ssh_key, ad_team_service, config};
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType, ParticipationStatus, Role};
mod worker;

/// Per-team SSH shell throttle. An interactive bastion isn't throughput-bound; the
/// real risk is one team exhausting resources by opening thousands of shells (each a
/// docker exec / tunnel stream / PTY). Cap concurrent shells + the new-shell rate,
/// keyed by participation.
const MAX_CONCURRENT_SHELLS: usize = 5;
const MAX_SHELLS_PER_MINUTE: usize = 30;
const MAX_GLOBAL_SHELLS: usize = 256;
const MAX_GLOBAL_CONNECTIONS: usize = 256;
const MAX_CONNECTIONS_PER_SOURCE: usize = 32;
const SSH_SESSION_TIMEOUT: Duration = Duration::from_secs(30 * 60);
static GLOBAL_SHELLS: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(MAX_GLOBAL_SHELLS)));
static GLOBAL_CONNECTIONS: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(MAX_GLOBAL_CONNECTIONS)));
static SOURCE_CONNECTIONS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<std::net::IpAddr, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

struct SshConnectionSlot {
    source: std::net::IpAddr,
    #[allow(dead_code)]
    global: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for SshConnectionSlot {
    fn drop(&mut self) {
        let mut sources = SOURCE_CONNECTIONS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let remove = sources.get_mut(&self.source).is_some_and(|connections| {
            *connections = connections.saturating_sub(1);
            *connections == 0
        });
        if remove {
            sources.remove(&self.source);
        }
    }
}

fn acquire_connection_slot(source: std::net::IpAddr) -> Option<SshConnectionSlot> {
    let global = Arc::clone(&GLOBAL_CONNECTIONS).try_acquire_owned().ok()?;
    let mut sources = SOURCE_CONNECTIONS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let connections = sources.entry(source).or_default();
    if *connections >= MAX_CONNECTIONS_PER_SOURCE {
        return None;
    }
    *connections += 1;
    Some(SshConnectionSlot { source, global })
}

#[derive(Default)]
struct TeamShells {
    active: usize,
    recent: std::collections::VecDeque<std::time::Instant>,
}
static SHELL_THROTTLE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<i32, TeamShells>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// RAII slot: decrements a team's active-shell count on drop. Stored on the
/// connection handler so an abruptly-dropped connection (kill -9) still frees it.
struct ShellSlot {
    pid: i32,
    #[allow(dead_code)]
    global: tokio::sync::OwnedSemaphorePermit,
    _distributed: Option<crate::services::proxy_admission::ProxyPermit>,
}
impl Drop for ShellSlot {
    fn drop(&mut self) {
        let mut map = SHELL_THROTTLE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ts) = map.get_mut(&self.pid) {
            ts.active = ts.active.saturating_sub(1);
        }
    }
}

/// Reserve a shell slot for a team, enforcing the concurrent + per-minute caps.
fn acquire_shell_slot(pid: i32) -> Result<ShellSlot, &'static str> {
    let global = Arc::clone(&GLOBAL_SHELLS)
        .try_acquire_owned()
        .map_err(|_| "the SSH service is busy — retry shortly")?;
    let now = std::time::Instant::now();
    let mut map = SHELL_THROTTLE.lock().unwrap_or_else(|e| e.into_inner());
    let ts = map.entry(pid).or_default();
    ts.recent
        .retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(60));
    if ts.active >= MAX_CONCURRENT_SHELLS {
        return Err("too many open shells for your team (max 5) — close one first");
    }
    if ts.recent.len() >= MAX_SHELLS_PER_MINUTE {
        return Err("opening shells too fast — wait a moment and retry");
    }
    ts.active += 1;
    ts.recent.push_back(now);
    Ok(ShellSlot {
        pid,
        global,
        _distributed: None,
    })
}

fn ssh_admission_subject(participation_id: i32) -> uuid::Uuid {
    let mut bytes = [0_u8; 16];
    bytes[..12].copy_from_slice(b"rsctf:ssh:v1");
    bytes[12..].copy_from_slice(&participation_id.to_be_bytes());
    uuid::Uuid::from_bytes(bytes)
}

fn ssh_admission_workload(participation_id: i32, challenge_id: i32) -> uuid::Uuid {
    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(b"rsctf:ss");
    bytes[8..12].copy_from_slice(&participation_id.to_be_bytes());
    bytes[12..].copy_from_slice(&challenge_id.to_be_bytes());
    uuid::Uuid::from_bytes(bytes)
}

const HOST_KEY_CFG: &str = "Ad:Ssh:HostKey";

mod endpoint;
pub use endpoint::jump_host;
pub(crate) use endpoint::listen_port;

/// Spawn the best-effort bastion listener as a shutdown-aware background task.
///
/// The returned handle deliberately is not a required-worker health signal: a
/// missing bastion must not take the API or round engine down. The process
/// lifecycle still tracks it so the socket and active SSH sessions are closed
/// before network ownership is released.
pub fn start(st: SharedState, shutdown: watch::Receiver<bool>) -> JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(e) = run(st, shutdown).await {
            tracing::warn!(error = %e, "ad_ssh: bastion stopped");
        }
    })
}

async fn run(
    st: SharedState,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if *shutdown.borrow() {
        return Ok(());
    }
    let host_key = tokio::select! {
        biased;
        _ = wait_for_shutdown(&mut shutdown) => return Ok(()),
        key = load_host_key(&st) => key,
    };
    let config = Arc::new(russh::server::Config {
        methods: MethodSet::from(&[MethodKind::PublicKey][..]),
        auth_rejection_time: Duration::from_secs(1),
        auth_rejection_time_initial: Some(Duration::from_millis(250)),
        max_auth_attempts: 3,
        inactivity_timeout: Some(Duration::from_secs(120)),
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        keys: vec![host_key],
        ..Default::default()
    });
    let addr = format!("0.0.0.0:{}", listen_port());
    let listener = tokio::select! {
        biased;
        _ = wait_for_shutdown(&mut shutdown) => return Ok(()),
        result = TcpListener::bind(&addr) => result?,
    };
    tracing::info!(addr = %addr, "ad_ssh: A&D SSH bastion listening");
    let mut sessions = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = wait_for_shutdown(&mut shutdown) => break,
            accepted = listener.accept() => {
                let (socket, peer) = accepted?;
                let source_ip = peer.ip();
                let Some(connection_slot) = acquire_connection_slot(source_ip) else {
                    // Reject before SSH identification/key exchange so an idle
                    // overflow socket cannot consume a russh session task.
                    drop(socket);
                    continue;
                };
                let handler = new_bastion_handler(
                    st.clone(),
                    source_ip,
                    connection_slot,
                );
                sessions.spawn(serve_connection(
                    Arc::clone(&config),
                    socket,
                    handler,
                    shutdown.clone(),
                ));
            }
            completed = sessions.join_next(), if !sessions.is_empty() => {
                if let Some(Err(error)) = completed {
                    tracing::debug!(%error, "ad_ssh: connection task failed");
                }
            }
        }
    }

    // Every connection sees the already-raised shutdown watch and sends a
    // protocol disconnect. Keep the service drain bounded by the same SSH
    // setup/close deadlines rather than detaching accepted sockets.
    let drain = async {
        while let Some(result) = sessions.join_next().await {
            if let Err(error) = result {
                tracing::debug!(%error, "ad_ssh: connection drain failed");
            }
        }
    };
    if tokio::time::timeout(Duration::from_secs(10), drain)
        .await
        .is_err()
    {
        sessions.abort_all();
        while sessions.join_next().await.is_some() {}
    }
    Ok(())
}

async fn serve_connection(
    config: Arc<russh::server::Config>,
    socket: tokio::net::TcpStream,
    handler: BastionHandler,
    mut shutdown: watch::Receiver<bool>,
) {
    let session = tokio::time::timeout(
        Duration::from_secs(8),
        russh::server::run_stream(config, socket, handler),
    )
    .await;
    let Ok(Ok(mut session)) = session else {
        return;
    };
    let handle = session.handle();
    tokio::select! {
        result = &mut session => {
            if let Err(error) = result {
                tracing::debug!(%error, "ad_ssh: session failed");
            }
        }
        _ = wait_for_shutdown(&mut shutdown) => {
            let _ = handle.disconnect(
                Disconnect::ByApplication,
                "rsctf is shutting down".to_string(),
                String::new(),
            ).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), &mut session).await;
        }
    }
}

async fn wait_for_shutdown(shutdown: &mut watch::Receiver<bool>) {
    while !*shutdown.borrow() {
        if shutdown.changed().await.is_err() {
            break;
        }
    }
}

/// Load the persisted Ed25519 host key (stable across restarts so clients don't
/// see host-key-changed warnings), generating + storing one on first use.
async fn load_host_key(st: &SharedState) -> PrivateKey {
    if let Ok(Some(row)) = config::Entity::find_by_id(HOST_KEY_CFG.to_string())
        .one(&st.db)
        .await
    {
        if let Some(pem) = row.value {
            if let Ok(key) = PrivateKey::from_openssh(&pem) {
                return key;
            }
        }
    }
    // Generate from a CSPRNG seed without coupling this module to russh's
    // rand_core version.
    let mut seed = [0u8; 32];
    rand::fill(&mut seed);
    let key = PrivateKey::new(
        KeypairData::Ed25519(Ed25519Keypair::from_seed(&seed)),
        "rsctf-ad-bastion",
    )
    .expect("ed25519 host key");
    if let Ok(pem) = key.to_openssh(russh::keys::ssh_key::LineEnding::LF) {
        let pem = pem.to_string();
        let saved = match config::Entity::find_by_id(HOST_KEY_CFG.to_string())
            .one(&st.db)
            .await
        {
            Ok(Some(existing)) => {
                let mut am: config::ActiveModel = existing.into();
                am.value = Set(Some(pem));
                am.update(&st.db).await.is_ok()
            }
            _ => config::ActiveModel {
                config_key: Set(HOST_KEY_CFG.to_string()),
                value: Set(Some(pem)),
                cache_keys: Set(None),
            }
            .insert(&st.db)
            .await
            .is_ok(),
        };
        if !saved {
            tracing::warn!("ad_ssh: could not persist host key (using ephemeral)");
        }
    }
    key
}

/// Re-resolve every mutable grant behind a team-shared SSH key. This is used at
/// authentication, before opening a shell, and periodically while it is open so
/// deleting a key, rejecting a participation, banning a member, ending a game, or
/// disabling a challenge or enabling ZIP patches revokes access without waiting
/// for the TCP session to end.
#[derive(sqlx::FromRow)]
struct SshAccess {
    game_id: i32,
    ad_self_hosted: bool,
}

const SSH_ACCESS_SQL: &str = concat!(
    r#"SELECT challenge.game_id, challenge.ad_self_hosted
         FROM "AdSshKeys" ssh_key
         JOIN "Participations" participation
           ON participation.id = ssh_key.participation_id
         JOIN "Games" game ON game.id = participation.game_id
         JOIN "Teams" team ON team.id = participation.team_id
         JOIN "GameChallenges" challenge
           ON challenge.id = $3 AND challenge.game_id = game.id
        WHERE ssh_key.id = $1 AND ssh_key.participation_id = $2
          AND ssh_key.fingerprint = $4
          AND participation.id = $2 AND participation.status = $5
          AND game.deletion_pending = FALSE
          AND game.start_time_utc <= statement_timestamp()
          AND statement_timestamp() <= game.end_time_utc
          AND "#,
    crate::services::ad::roster::shared_credential_team_predicate_sql!("team", "$6"),
    r#"
          AND challenge."Type" = $7
          AND challenge.is_enabled = TRUE
          AND challenge.deletion_pending = FALSE
          AND challenge.review_status = $8
          AND (challenge.ad_self_hosted OR NOT EXISTS (
              SELECT 1 FROM "AdPatchStarters" starter
               WHERE starter.challenge_id = challenge.id AND starter.zip_patch_enabled
          ))"#,
    include_str!("ssh/recent_flag_gate.sql"),
    r#"
        LIMIT 1"#
);

async fn validate_ssh_access(
    st: &SharedState,
    key_id: i32,
    participation_id: i32,
    challenge_id: i32,
    expected_fingerprint: &str,
) -> Result<SshAccess, &'static str> {
    let _permit = crate::services::authorization_lease::try_query_permit()
        .ok_or("authorization capacity exceeded")?;
    tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_as::<_, SshAccess>(SSH_ACCESS_SQL)
            .bind(key_id)
            .bind(participation_id)
            .bind(challenge_id)
            .bind(expected_fingerprint)
            .bind(ParticipationStatus::Accepted as i16)
            .bind(Role::Banned as i16)
            .bind(ChallengeType::AttackDefense as i16)
            .bind(ChallengeReviewStatus::Active as i16)
            .bind(super::AD_FLAG_LIFETIME_TICKS_DEFAULT)
            .fetch_optional(st.pg()),
    )
    .await
    .map_err(|_| "database timeout")?
    .map_err(|_| "database error")?
    .ok_or("SSH authorization has been revoked")
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct SshLeaseKey {
    key_id: i32,
    participation_id: i32,
    challenge_id: i32,
    fingerprint: String,
}

static SSH_LEASE_GENERATIONS: std::sync::LazyLock<
    Arc<crate::services::authorization_lease::LeaseGenerationCache<SshLeaseKey>>,
> = std::sync::LazyLock::new(crate::services::authorization_lease::LeaseGenerationCache::new);

async fn wait_for_ssh_revocation(
    st: SharedState,
    key_id: i32,
    participation_id: i32,
    challenge_id: i32,
    fingerprint: String,
) {
    let key = SshLeaseKey {
        key_id,
        participation_id,
        challenge_id,
        fingerprint: fingerprint.clone(),
    };
    let (mut subscription, owner) = SSH_LEASE_GENERATIONS.subscribe(key);
    if let Some(owner) = owner {
        let jitter = Duration::from_millis(u64::from(participation_id.unsigned_abs() % 1_000));
        drop(tokio::spawn(owner.drive(
            Duration::from_secs(15) + jitter,
            move || {
                let st = st.clone();
                let fingerprint = fingerprint.clone();
                async move {
                    validate_ssh_access(&st, key_id, participation_id, challenge_id, &fingerprint)
                        .await
                        .is_ok()
                }
            },
        )));
    }
    subscription.invalidated().await;
}

fn new_bastion_handler(
    st: SharedState,
    source_ip: std::net::IpAddr,
    connection_slot: SshConnectionSlot,
) -> BastionHandler {
    BastionHandler {
        st,
        connection_slot,
        ssh_key_id: None,
        ssh_key_fingerprint: None,
        participation_id: None,
        challenge_id: None,
        cols: 80,
        rows: 24,
        exec_id: None,
        exec_input: None,
        shell_slot: None,
        byoc_exec: None,
        observer_guard: None,
        source_ip,
    }
}

struct BastionHandler {
    observer_guard: Option<tokio_util::sync::DropGuard>,
    st: SharedState,
    /// Bounds even unauthenticated TCP/auth work before any database lookup.
    #[allow(dead_code)]
    connection_slot: SshConnectionSlot,
    /// The concrete credential row must remain present for the session's lease.
    ssh_key_id: Option<i32>,
    /// Exact credential revision offered at authentication time. An in-place
    /// team key rotation keeps the row id, so the fingerprint must be leased too.
    ssh_key_fingerprint: Option<String>,
    /// Resolved at auth time from the offered key's registered `AdSshKey`.
    participation_id: Option<i32>,
    /// The SSH username — the challenge id to shell into.
    challenge_id: Option<i32>,
    cols: u32,
    rows: u32,
    exec_id: Option<String>,
    exec_input: Option<Pin<Box<dyn AsyncWrite + Send>>>,
    /// Throttle slot (concurrent + rate cap) — held for the connection's life so a
    /// dropped connection (even kill -9) frees it. Anchored to the handler, NOT the
    /// pump task, which can exit for reasons the connection outlives.
    shell_slot: Option<ShellSlot>,
    /// Keeps the BYOC tunnel fast-polling while a shell is open (else keystroke I/O
    /// is 50ms-batched). Dropped with the handler on connection close.
    byoc_exec: Option<crate::services::byoc_tunnel::ExecGuard>,
    source_ip: std::net::IpAddr,
}

impl BastionHandler {
    /// Look up the team's container for the authenticated (participation, challenge),
    /// `docker exec` an interactive shell, and bridge it to the SSH channel. Returns
    /// a user-facing error string on any failure.
    async fn open_shell(
        &mut self,
        channel: ChannelId,
        handle: russh::server::Handle,
    ) -> Result<(), String> {
        if self.shell_slot.is_some() || self.exec_input.is_some() || self.byoc_exec.is_some() {
            return Err("this SSH connection already has an active shell".to_string());
        }
        let pid = self.participation_id.ok_or("not authenticated")?;
        let key_id = self.ssh_key_id.ok_or("not authenticated")?;
        let fingerprint = self
            .ssh_key_fingerprint
            .clone()
            .ok_or("not authenticated")?;
        let cid = self
            .challenge_id
            .ok_or("connect as ssh <challenge-id>@host (the number before @)")?;

        let challenge = validate_ssh_access(&self.st, key_id, pid, cid, &fingerprint).await?;

        // Throttle BEFORE opening anything (docker exec or tunnel stream); the slot
        // lives on the handler, so a dropped connection releases it.
        let mut shell_slot = acquire_shell_slot(pid)?;
        shell_slot._distributed = Some(
            self.st
                .proxy_admission
                .try_acquire_ssh_distributed(
                    self.st.pg(),
                    ssh_admission_subject(pid),
                    pid,
                    challenge.game_id,
                    ssh_admission_workload(pid, cid),
                    self.source_ip,
                )
                .await
                .ok_or("the SSH service is busy — retry shortly")?,
        );
        self.shell_slot = Some(shell_slot);

        // Self-hosted (BYOC) challenge: the service runs on the team's own machine,
        // reachable only via its agent tunnel — route the shell over an 'E' stream
        // (the agent docker-exec's a shell in ITS service container). Platform-hosted
        // challenges fall through to the local docker-exec path below.
        if challenge.ad_self_hosted {
            return self
                .open_shell_byoc(key_id, pid, cid, fingerprint, channel, handle)
                .await;
        }

        let svc = ad_team_service::Entity::find()
            .filter(ad_team_service::Column::ParticipationId.eq(pid))
            .filter(ad_team_service::Column::ChallengeId.eq(cid))
            .filter(ad_team_service::Column::GameId.eq(challenge.game_id))
            .one(&self.st.db)
            .await
            .map_err(|_| "database error")?
            .ok_or("no A&D service for that challenge on your team")?;
        let backend = svc
            .container_id
            .filter(|c| !c.is_empty())
            .ok_or("your container isn't running yet — ask the operator to Ensure containers")?;
        if let Some(target) = crate::services::worker::WorkerHandle::from_backend_id(&backend)
            .map_err(|_| "invalid team worker assignment")?
        {
            let identity = SshLeaseKey {
                key_id,
                participation_id: pid,
                challenge_id: cid,
                fingerprint,
            };
            return self
                .open_worker_shell(identity, target, channel, handle)
                .await;
        }
        let container = self
            .st
            .containers
            .resolve_interactive_exec_target(&backend)
            .await
            .map_err(|error| {
                tracing::warn!(participation = pid, challenge = cid, %error,
                    "A&D SSH container ownership check failed");
                "your container identity is no longer valid — ask the operator to Ensure containers"
                    .to_string()
            })?;

        let docker = Docker::connect_with_local_defaults().map_err(|_| "docker unavailable")?;
        let exec = docker
            .create_exec(
                &container,
                CreateExecOptions {
                    attach_stdin: Some(true),
                    attach_stdout: Some(true),
                    attach_stderr: Some(true),
                    tty: Some(true),
                    env: Some(vec![
                        "TERM=xterm-256color".to_string(),
                        format!("COLUMNS={}", self.cols),
                        format!("LINES={}", self.rows),
                    ]),
                    cmd: Some(vec![
                        "/bin/sh".to_string(),
                        "-c".to_string(),
                        "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi"
                            .to_string(),
                    ]),
                    ..Default::default()
                },
            )
            .await
            .map_err(|e| format!("could not start a shell: {e}"))?;
        self.exec_id = Some(exec.id.clone());

        let started = docker
            .start_exec(&exec.id, None)
            .await
            .map_err(|e| format!("could not start a shell: {e}"))?;
        let StartExecResults::Attached { mut output, input } = started else {
            return Err("shell did not attach".to_string());
        };
        self.exec_input = Some(input);
        let _ = docker
            .resize_exec(
                &exec.id,
                ResizeExecOptions {
                    height: self.rows as u16,
                    width: self.cols as u16,
                },
            )
            .await;

        // Pump container output → SSH channel until the shell exits.
        let st = self.st.clone();
        let observer = crate::services::ad::patches::ssh_observer::Session {
            st: st.clone(),
            game: challenge.game_id,
            participation: pid,
            challenge: cid,
            service: svc.id,
            backend,
        };
        let closed = tokio_util::sync::CancellationToken::new();
        self.observer_guard = Some(closed.clone().drop_guard());
        let pump_guard = closed.clone().drop_guard();
        tokio::spawn(observer.watch(closed));
        tokio::spawn(async move {
            let _pump_guard = pump_guard;
            let revoked = wait_for_ssh_revocation(st, key_id, pid, cid, fingerprint);
            tokio::pin!(revoked);
            let lifetime = tokio::time::sleep(SSH_SESSION_TIMEOUT);
            tokio::pin!(lifetime);
            loop {
                tokio::select! {
                    chunk = output.next() => match chunk {
                        Some(Ok(log)) => {
                            if handle.data(channel, log.into_bytes()).await.is_err() {
                                break;
                            }
                        }
                        Some(Err(_)) | None => break,
                    },
                    _ = &mut revoked => {
                        let _ = handle.disconnect(
                            Disconnect::ByApplication,
                            "SSH authorization revoked".to_string(),
                            String::new(),
                        ).await;
                        break;
                    }
                    _ = &mut lifetime => {
                        let _ = handle.disconnect(
                            Disconnect::ByApplication,
                            "SSH session lifetime reached".to_string(),
                            String::new(),
                        ).await;
                        break;
                    }
                }
            }
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }

    /// Route an interactive shell to a self-hosted (BYOC) service over the team's
    /// agent tunnel: open an `'E'` stream (the agent docker-exec's a shell in ITS
    /// service container) and bridge it to the SSH channel. `exec_id` stays `None`, so
    /// the local-docker resize path in `window_change_request` is cleanly skipped.
    async fn open_shell_byoc(
        &mut self,
        key_id: i32,
        pid: i32,
        cid: i32,
        fingerprint: String,
        channel: ChannelId,
        handle: russh::server::Handle,
    ) -> Result<(), String> {
        let (stream, guard) = crate::services::byoc_tunnel::open_exec_stream(
            &self.st,
            pid,
            cid,
            self.cols as u16,
            self.rows as u16,
        )
        .await
        .ok_or("your BYOC agent isn't connected — run the setup.sh bundle and retry")?;
        self.byoc_exec = Some(guard);

        use tokio_util::compat::FuturesAsyncReadCompatExt;
        self.attach_remote_shell(
            stream.compat(),
            channel,
            handle,
            wait_for_ssh_revocation(self.st.clone(), key_id, pid, cid, fingerprint),
        );
        Ok(())
    }

    fn attach_remote_shell(
        &mut self,
        stream: impl tokio::io::AsyncRead + AsyncWrite + Send + 'static,
        channel: ChannelId,
        handle: russh::server::Handle,
        revoked: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let (mut rd, wr) = tokio::io::split(stream);
        self.exec_input = Some(Box::pin(wr));
        tokio::spawn(async move {
            let mut buf = [0u8; 8192];
            tokio::pin!(revoked);
            let lifetime = tokio::time::sleep(SSH_SESSION_TIMEOUT);
            tokio::pin!(lifetime);
            loop {
                tokio::select! {
                    read = tokio::io::AsyncReadExt::read(&mut rd, &mut buf) => match read {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if handle
                                .data(channel, bytes::Bytes::copy_from_slice(&buf[..n]))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    },
                    _ = &mut revoked => {
                        let _ = handle.disconnect(
                            Disconnect::ByApplication,
                            "SSH authorization revoked".to_string(),
                            String::new(),
                        ).await;
                        break;
                    }
                    _ = &mut lifetime => {
                        let _ = handle.disconnect(
                            Disconnect::ByApplication,
                            "SSH session lifetime reached".to_string(),
                            String::new(),
                        ).await;
                        break;
                    }
                }
            }
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
    }
}

impl Handler for BastionHandler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        public_key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let rejected = || Auth::Reject {
            proceed_with_methods: None,
            partial_success: false,
        };
        let Ok(challenge_id) = user.trim().parse::<i32>() else {
            return Ok(rejected());
        };
        let fingerprint = public_key
            .public_key
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let key = {
            let Some(_permit) = crate::services::authorization_lease::try_query_permit() else {
                return Ok(rejected());
            };
            match tokio::time::timeout(
                Duration::from_secs(3),
                ad_ssh_key::Entity::find()
                    .filter(ad_ssh_key::Column::Fingerprint.eq(&fingerprint))
                    .one(&self.st.db),
            )
            .await
            {
                Ok(Ok(Some(key))) => key,
                _ => return Ok(rejected()),
            }
        };
        if validate_ssh_access(
            &self.st,
            key.id,
            key.participation_id,
            challenge_id,
            &fingerprint,
        )
        .await
        .is_err()
        {
            return Ok(rejected());
        }
        self.ssh_key_id = Some(key.id);
        self.ssh_key_fingerprint = Some(fingerprint.clone());
        self.participation_id = Some(key.participation_id);
        self.challenge_id = Some(challenge_id);
        // Best-effort last-used bump must not retain an auth handler indefinitely
        // or stamp a concurrently rotated credential as already used.
        let bump = sqlx::query(
            r#"UPDATE "AdSshKeys" SET last_used_at_utc = $3
                WHERE id = $1 AND fingerprint = $2"#,
        )
        .bind(key.id)
        .bind(&fingerprint)
        .bind(chrono::Utc::now())
        .execute(self.st.pg());
        let _ = tokio::time::timeout(Duration::from_secs(1), bump).await;
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.cols = col_width;
        self.rows = row_height;
        let _ = session.handle().channel_success(channel).await;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let handle = session.handle();
        match self.open_shell(channel, handle.clone()).await {
            Ok(()) => {
                let _ = handle.channel_success(channel).await;
            }
            Err(msg) => {
                self.exec_input = None;
                self.byoc_exec = None;
                self.shell_slot = None;
                let _ = session.data(channel, format!("\r\n{msg}\r\n").into_bytes());
                let _ = handle.close(channel).await;
            }
        }
        Ok(())
    }

    async fn data(
        &mut self,
        _channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(input) = self.exec_input.as_mut() {
            let _ = input.write_all(data).await;
            let _ = input.flush().await;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn window_change_request(
        &mut self,
        _channel: ChannelId,
        col_width: u32,
        row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.cols = col_width;
        self.rows = row_height;
        if let Some(id) = self.exec_id.clone() {
            if let Ok(docker) = Docker::connect_with_local_defaults() {
                let _ = docker
                    .resize_exec(
                        &id,
                        ResizeExecOptions {
                            height: row_height as u16,
                            width: col_width as u16,
                        },
                    )
                    .await;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod source_session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_ssh_lease_is_one_bounded_roster_aware_query() {
        assert!(!SSH_ACCESS_SQL.contains(';'));
        assert!(SSH_ACCESS_SQL.contains("LIMIT 1"));
        for gate in [
            "ssh_key.participation_id = $2",
            "ssh_key.fingerprint = $4",
            "participation.status = $5",
            "game.deletion_pending = FALSE",
            "game.start_time_utc <= statement_timestamp()",
            "statement_timestamp() <= game.end_time_utc",
            "NOT team.deletion_pending",
            "account.id IS NULL OR account.role = $6",
            "challenge.deletion_pending = FALSE",
            "challenge.review_status = $8",
            "starter.challenge_id = challenge.id AND starter.zip_patch_enabled",
        ] {
            assert!(SSH_ACCESS_SQL.contains(gate), "SSH lease lost gate: {gate}");
        }
        assert_eq!(MAX_GLOBAL_SHELLS, 256);
        assert_eq!(MAX_GLOBAL_CONNECTIONS, 256);
        assert_eq!(MAX_CONNECTIONS_PER_SOURCE, 32);
        let source = include_str!("ssh.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        assert_eq!(production.matches("wait_for_ssh_revocation(").count(), 3);
        assert!(include_str!("ssh/worker.rs").contains("wait_for_ssh_revocation("));
        assert!(production.contains("try_acquire_ssh_distributed"));
        assert!(!production.contains("tokio::time::interval(Duration::from_secs(15))"));
        let accepted = production.find("listener.accept()").unwrap();
        let admitted = production[accepted..]
            .find("acquire_connection_slot(source_ip)")
            .unwrap()
            + accepted;
        let served = production[admitted..]
            .find("sessions.spawn(serve_connection")
            .unwrap()
            + admitted;
        assert!(accepted < admitted && admitted < served);

        let key = |fingerprint: &str| SshLeaseKey {
            key_id: 7,
            participation_id: 11,
            challenge_id: 13,
            fingerprint: fingerprint.to_owned(),
        };
        assert!(key("SHA256:old") != key("SHA256:rotated"));
    }

    #[test]
    fn unauthenticated_connections_have_a_releasing_source_ceiling() {
        let source = "198.51.100.77".parse().unwrap();
        let slots = (0..MAX_CONNECTIONS_PER_SOURCE)
            .map(|_| acquire_connection_slot(source).expect("source slot"))
            .collect::<Vec<_>>();
        assert!(acquire_connection_slot(source).is_none());
        drop(slots);
        assert!(acquire_connection_slot(source).is_some());
    }
}
