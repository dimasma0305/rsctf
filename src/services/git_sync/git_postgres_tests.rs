use super::*;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_content_scheduled_and_manual_scans_reopen_legacy_blocks() {
    use crate::services::git_sync::tests::repository_fixture::repository_fixture;
    use crate::services::repo_binding_scheduler::run_fixture_scan;
    use crate::services::repository_bindings::RepoScanOutcome;

    let repo = repository_fixture().await;
    let f = Fixture::new().await;
    let id = repo.binding.id;
    sqlx::query(r#"UPDATE "RepoBindings" SET repo_url=$2 WHERE id=$1"#)
        .bind(id)
        .bind(URL)
        .execute(repo.state.pg())
        .await
        .unwrap();
    let event = f.source.join("event");
    let manifest = event.join("web/challenge.yaml");
    std::fs::create_dir_all(event.join("web")).unwrap();
    std::fs::write(event.join(".gzevent"), "title: Repository event\n").unwrap();
    let write = |title: &str| {
        std::fs::write(
            &manifest,
            format!(
                "name: {title}\ntype: StaticAttachment\ndescription: Read this\nflags: [sample]\n"
            ),
        )
        .unwrap()
    };
    write("Before");
    f.commit("initial content").await;
    let scan = |manual| {
        CONFIG.scope(
            f.config.clone(),
            run_fixture_scan(repo.state.clone(), id, manual),
        )
    };
    let first = scan(true).await.unwrap();
    assert_eq!(first.challenges_imported, 1, "{first:?}");
    sqlx::query(r#"UPDATE "Games" SET koth_scoring_start_round=1 WHERE id=$1"#)
        .bind(repo.game.id)
        .execute(repo.state.pg())
        .await
        .unwrap();
    write("Corrected");
    std::fs::create_dir_all(event.join("new")).unwrap();
    std::fs::write(
        event.join("new/challenge.yaml"),
        "name: Additional\ntype: StaticAttachment\ndescription: New path\nflags: [other]\n",
    )
    .unwrap();
    let commit = f.commit("correction plus new path").await;
    sqlx::query(
        r#"UPDATE "RepoBindings" SET scan_outcome='PolicyBlocked', blocked_commit_sha=$2,
        scan_blocked_game_ids=ARRAY[$3::integer] WHERE id=$1"#,
    )
    .bind(id)
    .bind(&commit)
    .bind(repo.game.id)
    .execute(repo.state.pg())
    .await
    .unwrap();
    let result = scan(false).await.unwrap();
    assert_eq!(result.outcome, RepoScanOutcome::Success, "{result:?}");
    assert_eq!(
        (result.challenges_updated, result.challenges_imported),
        (1, 1)
    );
    let history = || {
        sqlx::query_scalar::<_, i64>(
            r#"SELECT count(*) FROM "RepoBindingScans" WHERE binding_id=$1"#,
        )
        .bind(id)
        .fetch_one(repo.state.pg())
    };
    let count = history().await.unwrap();
    let probe = scan(false).await.unwrap();
    assert_eq!(probe.outcome, RepoScanOutcome::NoChange);
    assert_eq!(history().await.unwrap(), count + 1);
    // Old versions advanced last_commit_sha on a partial scan. Re-open even
    // if the latest scan history happens to be a clean import for that SHA.
    sqlx::query(
        r#"UPDATE "RepoBindings" SET scan_outcome='LiveContent',blocked_commit_sha=$2 WHERE id=$1"#,
    )
    .bind(id)
    .bind(&commit)
    .execute(repo.state.pg())
    .await
    .unwrap();
    assert_eq!(scan(false).await.unwrap().outcome, RepoScanOutcome::Success);
    write("Final");
    f.commit("another change").await;
    assert_eq!(scan(false).await.unwrap().challenges_updated, 2);
    let manual = scan(true).await.unwrap();
    assert_eq!(manual.outcome, RepoScanOutcome::NoChange);
    assert_eq!(manual.challenges_updated, 0);
    std::fs::remove_file(&manifest).unwrap();
    f.commit("remove original manifest").await;
    assert_eq!(scan(true).await.unwrap().outcome, RepoScanOutcome::Success);
    let titles = sqlx::query_scalar::<_, String>(
        r#"SELECT title FROM "GameChallenges" WHERE game_id=$1 ORDER BY title"#,
    )
    .bind(repo.game.id)
    .fetch_all(repo.state.pg())
    .await
    .unwrap();
    assert_eq!(titles, ["Additional", "Final"]);
    drop(repo.state);
    repo.test_db.close().await;
    tokio::fs::remove_dir_all(repo.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn postgres_publication_serializes_consumers_and_preserves_import_snapshot() {
    let db = crate::utils::test_database::TestDatabase::new("repo_generations").await;
    let mut f = Fixture::new().await;
    let guard = lock_checkout_distributed(&db.pool, &f.live).await.unwrap();
    CONFIG
        .scope(f.config.clone(), guard.sync_repo(URL, None, &f.live))
        .await
        .unwrap();
    let snapshot = guard.immutable_snapshot(&f.live, 24).await.unwrap();
    std::fs::write(f.source.join("README"), "new generation").unwrap();
    let new_head = f.commit("new generation").await;
    let writer = lock_checkout_distributed(&db.pool, &f.live).await.unwrap();
    let mut consumers = Vec::new();
    // All three path readers use the same production fence. Import continues
    // concurrently from its immutable snapshot while the live tree is replaced.
    for operation in ["scan", "reconciliation", "push-on-edit"] {
        let pool = db.pool.clone();
        let checkout = f.live.clone();
        let expected = new_head.clone();
        consumers.push(tokio::spawn(async move {
            let _guard = lock_checkout_distributed(&pool, &checkout).await.unwrap();
            assert_eq!(head_sha(&checkout).await.unwrap(), expected, "{operation}");
            assert_eq!(
                std::fs::read_to_string(checkout.join("README")).unwrap(),
                "new generation",
                "{operation}"
            );
        }));
    }
    // Bypass the local mutex to exercise the PostgreSQL session fence directly,
    // as a second replica would. It must also wait until publication finishes.
    let pool = db.pool.clone();
    let checkout = f.live.clone();
    let mut other_replica = tokio::spawn(async move {
        CheckoutSessionLock::acquire(&pool, &format!("git-checkout:{}", checkout.display()))
            .await
            .unwrap()
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut other_replica)
            .await
            .is_err()
    );
    assert!(consumers.iter().all(|task| !task.is_finished()));
    CONFIG
        .scope(
            f.config.clone(),
            writer.sync_repo(URL, Some("main"), &f.live),
        )
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(snapshot.path().join("README")).unwrap(),
        "generation one"
    );
    drop(writer);
    drop(other_replica.await.unwrap());
    for task in consumers {
        task.await.unwrap();
    }
    // Use the real push helper, then synchronize its remote result without
    // detaching the branch or reintroducing unreachable packs.
    git(
        &f.source,
        &["config", "receive.denyCurrentBranch", "updateInstead"],
    )
    .await;
    let token = "FIXTURE_TOKEN";
    let authenticated = GitCredentials::new(token).apply(URL);
    f.config.git_args.extend([
        "-c".into(),
        format!(
            "url.file://{}.insteadOf={authenticated}",
            f.source.display()
        ),
    ]);
    let guard = lock_checkout_distributed(&db.pool, &f.live).await.unwrap();
    std::fs::write(f.live.join("README"), "organizer edit").unwrap();
    CONFIG
        .scope(
            f.config.clone(),
            guard.push_files(&["README".into()], URL, token, "organizer edit"),
        )
        .await
        .unwrap();
    CONFIG
        .scope(
            f.config.clone(),
            guard.sync_repo(URL, Some("main"), &f.live),
        )
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(f.source.join("README")).unwrap(),
        "organizer edit"
    );
    assert_eq!(
        git(&f.live, &["rev-parse", "--abbrev-ref", "HEAD"]).await,
        "main"
    );
    drop(guard);
    snapshot.cleanup().await.unwrap();
    f.settled().await;
    cleanup_abandoned_checkouts(&db.pool, f.root.path())
        .await
        .unwrap();
    db.close().await;
}
