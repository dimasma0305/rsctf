use super::*;

#[tokio::test]
async fn unknown_yaml_key_cannot_replace_the_published_checkout() {
    let fixture = Fixture::new().await;
    fixture.sync(None).await.unwrap();
    let previous = head_sha(&fixture.live).await.unwrap();
    std::fs::write(
        fixture.source.join("challenge.yaml"),
        "name: Invalid\ntype: StaticAttachment\nscoreCurv: Linear\n",
    )
    .unwrap();
    fixture.commit("misspelled scoring setting").await;
    let error = fixture.sync(None).await.unwrap_err().to_string();
    assert!(error.contains("challenge.yaml"));
    assert_eq!(head_sha(&fixture.live).await.unwrap(), previous);
    fixture.settled().await;
}

#[tokio::test]
async fn ignored_challenge_does_not_block_publication_of_other_changes() {
    let f = Fixture::new().await;
    f.sync(None).await.unwrap();
    std::fs::write(
        f.source.join("challenge.yaml"),
        "name: Opted out\nignore: true\n",
    )
    .unwrap();
    std::fs::write(f.source.join("README"), "unrelated update").unwrap();
    let expected = f.commit("update beside ignored challenge").await;
    f.sync(None).await.unwrap();
    assert_eq!(head_sha(&f.live).await.unwrap(), expected);
    assert_eq!(
        std::fs::read_to_string(f.live.join("README")).unwrap(),
        "unrelated update"
    );
    f.settled().await;
}

#[tokio::test]
async fn explicit_tag_wins_over_an_identically_named_branch() {
    let f = Fixture::new().await;
    let tagged = head_sha(&f.source).await.unwrap();
    git(&f.source, &["tag", "same-name"]).await;
    std::fs::write(f.source.join("README"), "branch contents").unwrap();
    let branch = f.commit("branch update").await;
    git(&f.source, &["branch", "same-name"]).await;
    f.sync(Some("same-name")).await.unwrap();
    assert_eq!(head_sha(&f.live).await.unwrap(), branch);
    f.sync(Some("refs/tags/same-name")).await.unwrap();
    assert_eq!(head_sha(&f.live).await.unwrap(), tagged);
    assert_eq!(
        git(&f.live, &["rev-parse", "--abbrev-ref", "HEAD"]).await,
        "HEAD"
    );
    f.sync(Some("refs/heads/same-name")).await.unwrap();
    assert_eq!(head_sha(&f.live).await.unwrap(), branch);
    f.settled().await;
}

#[tokio::test]
async fn in_flight_git_quota_stops_a_real_clone_before_its_deadline() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("README"), "new").unwrap();
    f.commit("new").await;
    let script = f.root.path().join("stall-pack");
    std::fs::write(&script, "#!/bin/sh\nsleep 30\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = f.root.path().join("gitconfig");
    std::fs::write(
        &config,
        format!("[uploadpack]\npackObjectsHook = {}\n", script.display()),
    )
    .unwrap();
    f.config.global_config = Some(config);
    f.config.limits.as_mut().unwrap().metadata = 1024;
    f.config.timeout = Some(Duration::from_secs(2));
    let result = f.sync(None).await;
    assert!(
        matches!(result, Err(AppError::PayloadTooLarge(_))),
        "{result:?}"
    );
    f.settled().await;
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
}

#[tokio::test]
async fn oversized_fresh_git_metadata_leaves_old_checkout_usable() {
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("README"), "new").unwrap();
    f.commit("new").await;
    f.config.limits.as_mut().unwrap().metadata = 1024;
    let error = f.sync(None).await.unwrap_err().to_string();
    assert!(error.contains("cumulative Git metadata"), "{error}");
    f.settled().await;
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
}

#[tokio::test]
async fn low_space_fails_before_any_clone_and_preserves_live_checkout() {
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    f.settled().await;
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("README"), "new").unwrap();
    f.commit("new").await;
    f.config.available = Some(0);
    let error = f.sync(None).await.unwrap_err().to_string();
    assert!(error.contains("filesystem has 0 free bytes"), "{error}");
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
    assert!(!std::fs::read_dir(f.root.path()).unwrap().any(|entry| {
        let entry = entry.unwrap();
        entry.file_type().unwrap().is_dir()
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with(".rsctf-sync-")
    }));
}

#[tokio::test]
async fn credentials_are_transient_even_when_clone_fails() {
    #[derive(Clone)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let logs = Arc::new(Mutex::new(Vec::new()));
    let writer = LogBuffer(logs.clone());
    // Other parallel fixtures can register the staging callsite first on a
    // thread with no subscriber. Keep both dispatches registered so tracing
    // checks per-thread interest instead of caching that thread's "never".
    let _silent = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let _subscriber = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .json()
            .with_writer(move || writer.clone())
            .finish(),
    );
    let mut f = Fixture::new().await;
    let token = "TEST_PRIVATE_TOKEN_NOT_FOR_LOGS";
    let authenticated = GitCredentials::new(token).apply(URL);
    f.config.git_args.extend([
        "-c".into(),
        format!(
            "url.file://{}.insteadOf={authenticated}",
            f.source.display()
        ),
    ]);
    CONFIG
        .scope(f.config.clone(), sync_repo(&authenticated, None, &f.live))
        .await
        .unwrap();
    assert_eq!(
        git(&f.live, &["config", "--get", "remote.origin.url"]).await,
        URL
    );
    let mut paths = vec![f.live.join(".git")];
    while let Some(path) = paths.pop() {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                paths.push(entry.path());
            } else {
                let bytes = std::fs::read(entry.path()).unwrap();
                assert!(
                    !bytes
                        .windows(token.len())
                        .any(|window| window == token.as_bytes()),
                    "credential persisted at {:?}",
                    entry.file_name()
                );
            }
        }
    }
    let error = CONFIG
        .scope(
            f.config.clone(),
            sync_repo(&authenticated, Some("missing"), &f.live),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(!error.contains(token));
    assert!(!sanitize(&format!("failed url.{authenticated}.insteadOf={URL}")).contains(token));
    f.settled().await;
    let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("staged_git_bytes"));
    assert!(logs.contains("live_content_bytes"));
    assert!(logs.contains("remaining_filesystem_bytes"));
    assert!(!logs.contains(token));
    assert!(!logs.contains(URL));
    assert!(!logs.contains("x-access-token"));
    assert!(logs.len() < 16 * 1024);
}

#[tokio::test]
async fn timeout_and_aborted_clone_reap_the_writer_before_reclaiming_stage() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("README"), "new").unwrap();
    f.commit("new").await;
    let script = f.root.path().join("delayed-pack");
    let pid_path = f.root.path().join("writer-pid");
    // Real clone/upload-pack runs and creates .git; pause only its pack producer.
    // Git accepts this hook only in protected (here fixture-global) configuration.
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\necho $$ > '{}'\nsleep 30\nexec \"$@\"\n",
            pid_path.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config_path = f.root.path().join("gitconfig");
    std::fs::write(
        &config_path,
        format!("[uploadpack]\npackObjectsHook = {}\n", script.display()),
    )
    .unwrap();
    f.config.global_config = Some(config_path);
    f.config.timeout = Some(Duration::from_millis(500));
    let error = f.sync(None).await.unwrap_err().to_string();
    assert!(error.contains("timed out"), "{error}");
    f.settled().await;
    let assert_reaped = || {
        let pid: i32 = std::fs::read_to_string(&pid_path)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // A minimal container init can retain an exited descendant as a zombie;
        // it has no descriptors and cannot write. The direct Git child is reaped
        // by wait_with_output before the checkout fence is released.
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            assert_eq!(
                stat.split_once(") ").unwrap().1.split_whitespace().next(),
                Some("Z")
            );
        }
    };
    assert_reaped();
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
    std::fs::remove_file(&pid_path).unwrap();
    f.config.timeout = None;
    let config = f.config.clone();
    let live = f.live.clone();
    let task = tokio::spawn(CONFIG.scope(config, async move { sync_repo(URL, None, &live).await }));
    tokio::time::timeout(Duration::from_secs(5), async {
        while !pid_path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    let _ = task.await;
    f.settled().await;
    assert_reaped();
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
}

#[tokio::test]
async fn fresh_generations_preserve_ref_identity_and_short_circuit() {
    let f = Fixture::new().await;
    f.sync(None).await.unwrap();
    use std::os::unix::fs::MetadataExt;
    let inode = std::fs::metadata(&f.live).unwrap().ino();
    f.sync(Some("refs/heads/main")).await.unwrap();
    assert_eq!(std::fs::metadata(&f.live).unwrap().ino(), inode);
    let first = head_sha(&f.live).await.unwrap();
    git(&f.source, &["tag", "-a", "release", "-m", "release"]).await;
    std::fs::write(f.source.join("README"), "generation two").unwrap();
    let second = f.commit("second").await;
    f.sync(Some("main")).await.unwrap();
    assert_eq!(head_sha(&f.live).await.unwrap(), second);
    assert_ne!(std::fs::metadata(&f.live).unwrap().ino(), inode);
    for reference in ["release", "refs/tags/release", &first] {
        f.sync(Some(reference)).await.unwrap();
        assert_eq!(head_sha(&f.live).await.unwrap(), first);
        assert_eq!(
            git(&f.live, &["rev-parse", "--abbrev-ref", "HEAD"]).await,
            "HEAD"
        );
    }
    f.sync(Some("main")).await.unwrap();
    assert_eq!(
        git(&f.live, &["rev-parse", "--abbrev-ref", "HEAD"]).await,
        "main"
    );
    git(&f.source, &["branch", "next"]).await;
    git(&f.source, &["symbolic-ref", "HEAD", "refs/heads/next"]).await;
    f.sync(None).await.unwrap();
    assert_eq!(
        git(&f.live, &["rev-parse", "--abbrev-ref", "HEAD"]).await,
        "next"
    );
    f.settled().await;
}

#[tokio::test]
async fn quota_manifest_and_snapshot_failures_preserve_known_good() {
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("large"), vec![42; 4096]).unwrap();
    f.commit("oversized").await;
    f.config.limits.as_mut().unwrap().file = 1024;
    let error = f.sync(None).await.unwrap_err().to_string();
    assert!(error.contains("file 4096 bytes"), "{error}");
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
    f.config.limits.as_mut().unwrap().file = 8192;
    std::fs::write(f.source.join("challenge.yaml"), "invalid: [").unwrap();
    f.commit("invalid manifest").await;
    assert!(f
        .sync(None)
        .await
        .unwrap_err()
        .to_string()
        .contains("validation failed"));
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
    std::fs::remove_file(f.source.join("challenge.yaml")).unwrap();
    std::os::unix::fs::symlink("../../outside", f.source.join("escape")).unwrap();
    f.commit("invalid link").await;
    assert!(f.sync(None).await.is_err());
    f.settled().await;
    assert_eq!(head_sha(&f.live).await.unwrap(), first);
}

#[tokio::test]
async fn cancellation_at_each_publication_boundary_waits_before_cleanup() {
    let mut f = Fixture::new().await;
    f.sync(None).await.unwrap();
    let first = head_sha(&f.live).await.unwrap();
    std::fs::write(f.source.join("README"), "new generation").unwrap();
    f.commit("new").await;
    for phase in ["created", "cloned", "validated"] {
        let ready = Arc::new(tokio::sync::Notify::new());
        f.config.pause = Some((phase, ready.clone()));
        let config = f.config.clone();
        let live = f.live.clone();
        let task =
            tokio::spawn(CONFIG.scope(config, async move { sync_repo(URL, None, &live).await }));
        tokio::time::timeout(Duration::from_secs(10), ready.notified())
            .await
            .unwrap();
        task.abort();
        let _ = task.await;
        f.settled().await;
        assert_eq!(head_sha(&f.live).await.unwrap(), first, "{phase}");
        assert_eq!(
            std::fs::read_to_string(f.live.join("README")).unwrap(),
            "generation one"
        );
        assert!(std::fs::read_dir(f.root.path()).unwrap().all(|entry| {
            let entry = entry.unwrap();
            !(entry.file_type().unwrap().is_dir()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".rsctf-sync-"))
        }));
    }
}
