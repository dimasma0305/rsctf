use super::*;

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
