//! Separate processes with no shared working tree or cache. The only body
//! prepared or executed must match the locally generated synthetic ZIP exactly.
use super::super::{checker, checker_gc};
use crate::storage::{BlobStorage, S3BlobStorage, SourceArchives};
use crate::utils::{codec::sha256_hex, error::AppError};
use std::{
    io::{Cursor, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

const PHASES: &[&str] = &[
    "ready", "prepared", "deleted", "observed", "restored", "verified",
];

fn run_id(prefix: &str) -> Option<&str> {
    let run = prefix.strip_prefix("checker-peer-")?;
    (run.len() == 32
        && run
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then_some(run)
}

fn archive(run: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    zip.start_file("checker/run.py", options).unwrap();
    writeln!(zip, "print('prepared')\n# {run}").unwrap();
    zip.start_file("source/context", options).unwrap();
    zip.write_all(&run.as_bytes().repeat(32768)).unwrap();
    zip.finish().unwrap().into_inner()
}

struct Workspace(PathBuf);

impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("rsctf-peer-{}", Uuid::new_v4()));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .unwrap();
        Self(path)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            if !std::thread::panicking() {
                panic!("Could not clean reader workspace ({})", error.kind());
            }
        }
    }
}

struct Peer {
    storage: Arc<S3BlobStorage>,
    run: String,
    multi_host: bool,
    host_tag: String,
}

impl Peer {
    fn marker(&self, phase: &str) -> Vec<u8> {
        format!("checker-peer-v1 {} {} {phase}", self.run, self.multi_host).into_bytes()
    }

    async fn missing(&self, body: &[u8]) -> bool {
        match self.storage.size(&sha256_hex(body)).await {
            Err(AppError::NotFound(_)) => true,
            Ok(size) if size == body.len() as u64 => false,
            _ => panic!("Object metadata check failed"),
        }
    }

    async fn store(&self, body: &[u8]) {
        let stored = self
            .storage
            .store("fixture", body)
            .await
            .unwrap_or_else(|_| panic!("Object publication failed"));
        assert_eq!(stored.hash, sha256_hex(body));
    }

    async fn delete(&self, body: &[u8]) {
        self.storage
            .delete(&sha256_hex(body))
            .await
            .unwrap_or_else(|_| panic!("Fixture removal failed"));
        assert!(self.missing(body).await);
    }

    async fn signal(&self, phase: &str) {
        self.store(&self.marker(phase)).await;
    }

    async fn wait(&self, phase: &str) {
        let marker = self.marker(phase);
        tokio::time::timeout(Duration::from_secs(120), async {
            while self.missing(&marker).await {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            let received = self
                .storage
                .load_bounded(&sha256_hex(&marker), marker.len())
                .await
                .unwrap_or_else(|_| panic!("Peer marker read failed"));
            assert!(received == marker);
        })
        .await
        .unwrap_or_else(|_| panic!("Peer timed out at {phase}"));
    }

    // Each peer writes a run-scoped witness before signalling readiness.
    // Read-after-write consistency is required. Never log raw host identifiers.
    async fn check_topology(&self, other: &str) {
        let own_boot = self.marker(&format!("{other}-{}", self.host_tag));
        assert_eq!(
            self.missing(&own_boot).await,
            self.multi_host,
            "Unexpected peer topology"
        );
    }

    async fn publish(&self, body: &[u8]) {
        let witness = self.marker(&format!("publisher-{}", self.host_tag));
        assert!(self.missing(body).await && self.missing(&witness).await);
        for phase in PHASES {
            assert!(
                self.missing(&self.marker(phase)).await,
                "Use a fresh disposable prefix"
            );
        }
        self.store(body).await;
        self.store(&witness).await;
        self.signal("ready").await;
        self.wait("prepared").await;
        self.check_topology("reader").await;
        self.delete(body).await;
        self.signal("deleted").await;
        self.wait("observed").await;
        self.store(body).await;
        self.signal("restored").await;
        self.wait("verified").await;
        self.delete(body).await;
        self.delete(&witness).await;
        for phase in PHASES {
            self.delete(&self.marker(phase)).await;
        }
    }

    async fn read(&self, body: &[u8]) {
        self.wait("ready").await;
        self.check_topology("publisher").await;
        let local = Workspace::new();
        let hash = sha256_hex(body);
        let sources = SourceArchives::new(self.storage.clone());
        let start = Instant::now();
        let cold = sources
            .load(&hash)
            .await
            .unwrap_or_else(|_| panic!("Cold read failed"));
        assert!(cold.as_ref() == body);
        let cold_us = start.elapsed().as_micros();
        let start = Instant::now();
        let warm = sources
            .load(&hash)
            .await
            .unwrap_or_else(|_| panic!("Warm read failed"));
        assert_eq!(warm.as_ptr(), cold.as_ptr());
        let warm_us = start.elapsed().as_micros();
        let start = Instant::now();
        let dest = checker::prepare_checker_from_archive(&local.0, 1, "archive-fixture", warm)
            .await
            .unwrap_or_else(|_| panic!("Peer preparation failed"))
            .unwrap();
        let lease = checker_gc::acquire_checker_execution_lease(Path::new(&dest)).unwrap();
        let prepare_ms = start.elapsed().as_millis();
        let witness = self.marker(&format!("reader-{}", self.host_tag));
        assert!(self.missing(&witness).await);
        self.store(&witness).await;
        self.signal("prepared").await;
        self.wait("deleted").await;
        self.delete(&witness).await;
        assert!(self.missing(body).await);
        assert!(matches!(
            sources.load(&hash).await,
            Err(AppError::ServiceUnavailable(_))
        ));

        // Only execute the known fixture, with no provider credentials.
        let output = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::process::Command::new(Path::new(&dest).join("venv/bin/python3"))
                .arg("-I")
                .arg("-B")
                .arg(Path::new(&dest).join("src/run.py"))
                .current_dir(&dest)
                .env_clear()
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(output.status.success() && output.stdout == b"prepared\n");
        drop(lease);
        self.signal("observed").await;
        self.wait("restored").await;
        let start = Instant::now();
        let restored = sources
            .load(&hash)
            .await
            .unwrap_or_else(|_| panic!("Restore failed"));
        assert!(restored.as_ref() == body);
        assert_ne!(restored.as_ptr(), cold.as_ptr());
        let recovery_us = start.elapsed().as_micros();
        let verified = sources
            .verify_stored(&hash)
            .await
            .unwrap_or_else(|_| panic!("Verification failed"));
        assert!(verified.as_ref() == body);
        drop(local);
        self.signal("verified").await;
        println!(
            "{}",
            serde_json::json!({
                "fixture":"checker-peer-reads", "multiHost":self.multi_host,
                "coldUs":cold_us, "warmUs":warm_us, "prepareMs":prepare_ms, "restoredReadUs":recovery_us
            })
        );
    }
}

#[test]
fn checker_peer_requires_disposable_names_and_reproducible_bytes() {
    let prefix = "checker-peer-0123456789abcdef0123456789abcdef";
    let run = run_id(prefix).unwrap();
    for invalid in [
        "assets",
        "checker-peer-",
        &format!("{prefix}/"),
        &prefix.to_uppercase(),
    ] {
        assert!(run_id(invalid).is_none());
    }
    assert!(archive(run) == archive(run));
    assert!(archive(run) != archive("abcdef0123456789abcdef0123456789"));
}

#[tokio::test]
#[ignore = "two processes, disposable strongly consistent S3 bucket and Python venv"]
async fn checker_archive_peer_publication_and_recovery() {
    assert!(std::env::var("RSCTF_RESTORE_DISPOSABLE").as_deref() == Ok("1"));
    let prefix = std::env::var("RSCTF_S3_PREFIX").unwrap();
    let run = run_id(&prefix).expect("Use checker-peer- and a fresh 32-digit lowercase hex nonce");
    let role = std::env::var("RSCTF_ARCHIVE_ROLE").unwrap();
    let multi_host = match std::env::var("RSCTF_ARCHIVE_SCOPE").as_deref() {
        Ok("multi-host") => true,
        Ok("local") => false,
        _ => panic!("Select local or multi-host scope"),
    };
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    assert!(Uuid::parse_str(boot.trim()).is_ok());
    let peer = Peer {
        storage: Arc::new(
            S3BlobStorage::try_from_env()
                .ok()
                .flatten()
                .expect("Configure disposable S3"),
        ),
        run: run.to_owned(),
        multi_host,
        host_tag: sha256_hex(format!("{run}:{}", boot.trim()).as_bytes()),
    };
    let fixture = archive(run);
    let start = Instant::now();
    tokio::time::timeout(Duration::from_secs(300), async {
        match role.as_str() {
            "publisher" => peer.publish(&fixture).await,
            "reader" => peer.read(&fixture).await,
            _ => panic!("Select publisher or reader"),
        }
    })
    .await
    .expect("Peer fixture timed out");
    println!(
        "{}",
        serde_json::json!({
            "fixture":"checker-peer", "role":role, "multiHost":multi_host,
            "archiveBytes":fixture.len(), "elapsedMs":start.elapsed().as_millis()
        })
    );
}
