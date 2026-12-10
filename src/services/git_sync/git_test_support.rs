//! Task-local test injection: absent from release binaries; no global env races.
use super::*;
use crate::services::git_sync::limits::CheckoutLimits;

#[derive(Clone, Default)]
pub(crate) struct Config {
    pub git_args: Vec<String>,
    pub(in crate::services::git_sync) limits: Option<CheckoutLimits>,
    pub global_config: Option<PathBuf>,
    pub timeout: Option<Duration>,
    pub available: Option<u64>,
    pub pause: Option<(&'static str, Arc<tokio::sync::Notify>)>,
}

tokio::task_local! { pub(crate) static CONFIG: Config; }

pub(super) async fn pause(phase: &str) {
    if let Ok(Some((target, ready))) = CONFIG.try_with(|config| config.pause.clone()) {
        if target == phase {
            ready.notify_one();
            staged::CANCEL.with(Clone::clone).cancelled().await;
        }
    }
}

pub(super) async fn git(cwd: &Path, args: &[&str]) -> String {
    let output = tokio::process::Command::new("git")
        .current_dir(cwd)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub(super) struct Fixture {
    pub root: TestRoot,
    pub source: PathBuf,
    pub live: PathBuf,
    pub config: Config,
}

pub(super) const URL: &str = "https://8.8.8.8/repository.git";

pub(super) struct TestRoot(PathBuf);
impl TestRoot {
    pub fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("rsctf-generation-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Fixture {
    pub async fn new() -> Self {
        let root = TestRoot::new();
        let source = root.path().join("source");
        let live = root.path().join("24");
        std::fs::create_dir(&source).unwrap();
        git(&source, &["init", "--initial-branch=main"]).await;
        git(&source, &["config", "user.name", "Repository test"]).await;
        git(&source, &["config", "user.email", "test@example.invalid"]).await;
        git(&source, &["config", "gc.auto", "0"]).await;
        std::fs::write(source.join("README"), "generation one").unwrap();
        git(&source, &["add", "."]).await;
        git(&source, &["commit", "-m", "initial"]).await;
        let config = Config {
            git_args: vec![
                "-c".into(),
                "protocol.file.allow=always".into(),
                "-c".into(),
                format!("url.file://{}.insteadOf={URL}", source.display()),
            ],
            limits: Some(CheckoutLimits {
                content: 128 * 1024 * 1024,
                file: 64 * 1024 * 1024,
                metadata: 512 * 1024 * 1024,
            }),
            ..Default::default()
        };
        Self {
            root,
            source,
            live,
            config,
        }
    }
    pub async fn sync(&self, reference: Option<&str>) -> AppResult<()> {
        CONFIG
            .scope(self.config.clone(), sync_repo(URL, reference, &self.live))
            .await
    }
    pub async fn commit(&self, message: &str) -> String {
        git(&self.source, &["add", "."]).await;
        git(&self.source, &["commit", "-m", message]).await;
        git(&self.source, &["rev-parse", "HEAD"]).await
    }
    pub async fn settled(&self) {
        let guard = lock_checkout(&self.live).await;
        // Drop-based retirement only removes the marker wrapper; explicit
        // recovery proves cancellation has finished and no writer remains.
        for _ in 0..20 {
            if guard.cleanup_stale().await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("checkout did not settle");
    }
}

#[path = "git_large_archive_tests.rs"]
mod large_archive;
#[path = "git_lifecycle_tests.rs"]
mod lifecycle;
#[path = "git_postgres_tests.rs"]
mod postgres;
