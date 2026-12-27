use super::super::{import_repository_snapshot_manifest, ImportPolicy};
use super::repository_fixture::repository_fixture;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_content_is_atomic_and_preserves_scoring_services_and_patch_sources() {
    let fixture = repository_fixture().await;
    let st = &fixture.state;
    let game = fixture.game.id;
    let binding = fixture.binding.id;
    let package = fixture
        .root
        .join("repos")
        .join(binding.to_string())
        .join("event/web");
    let manifest = package.join("challenge.yaml");
    let source = format!("binding/{binding}/event/web/challenge.yaml");
    let handout = package.join("handout.txt");
    tokio::fs::create_dir_all(package.join("src"))
        .await
        .unwrap();
    tokio::fs::write(package.join("src/Dockerfile"), "FROM scratch\n")
        .await
        .unwrap();
    tokio::fs::write(&handout, "original").await.unwrap();
    tokio::fs::write(&manifest, "name: Original\ntype: AttackDefense\nhints: [first, second]\nprovide: handout.txt\ncontainer:\n  exposePort: 8080\nad:\n  zipPatch: true\n").await.unwrap();
    let full = || {
        import_repository_snapshot_manifest(
            st,
            game,
            &manifest,
            ImportPolicy::Trusted,
            binding,
            &source,
        )
    };
    let id = full().await.unwrap().challenge_id;
    sqlx::query(r#"UPDATE "GameChallenges" SET build_status=1,build_image_digest=$2 WHERE id=$1"#)
        .bind(id)
        .bind(format!("sha256:{}", "a".repeat(64)))
        .execute(st.pg())
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour', ad_scoring_start_round=1 WHERE id=$1"#)
        .bind(game).execute(st.pg()).await.unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=true, released_hint_count=2, submission_count=12 WHERE id=$1"#)
        .bind(id).execute(st.pg()).await.unwrap();
    let retained = || {
        sqlx::query_scalar::<_, serde_json::Value>(
        r#"SELECT jsonb_build_array(
            to_jsonb(c) - ARRAY['title','content','hints','released_hint_count','revision','attachment_id'],
            to_jsonb(s))
           FROM "GameChallenges" c JOIN "AdPatchStarters" s ON s.challenge_id=c.id WHERE c.id=$1"#,
    ).bind(id).fetch_one(st.pg())
    };
    let previous = retained().await.unwrap();
    let visible = || {
        sqlx::query_as::<_, (String,String,i32,i64,i32)>(
        r#"SELECT title,content,released_hint_count,revision,attachment_id FROM "GameChallenges" WHERE id=$1"#,
    ).bind(id).fetch_one(st.pg())
    };
    let before = visible().await.unwrap();
    assert!(full().await.is_err());
    let policy = fixture.scan_policy().await;
    let live =
        || import_repository_snapshot_manifest(st, game, &manifest, policy, binding, &source);
    let updated = "name: New\ntype: AttackDefense\nauthor: QA\ndescription: fixed\nhints: [first, changed, extra]\nprovide: handout.txt\ncontainer:\n  exposePort: 8080\n";
    tokio::fs::write(&manifest, updated).await.unwrap();
    tokio::fs::write(package.join("src/Dockerfile"), "changed")
        .await
        .unwrap();
    tokio::fs::remove_file(&handout).await.unwrap();
    assert!(live().await.is_err());
    assert_eq!(visible().await.unwrap(), before);
    tokio::fs::write(&handout, "corrected").await.unwrap();
    assert!(
        live().await.is_err(),
        "A registered ZIP tree cannot silently change"
    );
    assert_eq!(visible().await.unwrap(), before);
    tokio::fs::write(package.join("src/Dockerfile"), "FROM scratch\n")
        .await
        .unwrap();
    let applied = live().await.unwrap();
    assert!(!applied.build_queued && applied.attachment_synced);
    let after = visible().await.unwrap();
    assert_eq!(after.0, "New");
    assert_eq!(after.1, "Author: **QA**\n\nfixed");
    assert_eq!(after.2, 1);
    assert_eq!(after.3, before.3 + 1);
    assert_ne!(after.4, before.4);
    assert!(!live().await.unwrap().build_queued);
    assert_eq!(visible().await.unwrap(), after);
    assert_eq!(retained().await.unwrap(), previous);
    assert!(import_repository_snapshot_manifest(
        st,
        game,
        &manifest,
        policy,
        binding,
        "binding/99999/event/web/challenge.yaml"
    )
    .await
    .is_err());
    tokio::fs::write(
        &manifest,
        updated.replace("AttackDefense", "StaticAttachment"),
    )
    .await
    .unwrap();
    assert!(live().await.is_err());
    assert_eq!(visible().await.unwrap(), after);
    let _new_owner = fixture.scan_policy().await;
    tokio::fs::write(&manifest, updated).await.unwrap();
    assert!(live().await.is_err(), "A superseded lease cannot publish");
    drop(fixture.state);
    fixture.test_db.close().await;
    tokio::fs::remove_dir_all(fixture.root).await.unwrap();
}
