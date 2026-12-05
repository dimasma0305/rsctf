use super::*;

fn archive(files: &[(&str, u32, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, mode, content) in files {
        zip.start_file(
            path,
            zip::write::SimpleFileOptions::default().unix_permissions(mode),
        )
        .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

async fn preview(router: &Router, user: &CurrentUser, zip: &[u8], allowed: bool) {
    for base in ["starter", "latest"] {
        let response = request(
            router,
            "POST",
            10,
            &format!("patch-preview?base={base}"),
            Some(user),
            Body::from(zip.to_vec()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["patchAllowed"], allowed, "{base}: {body}");
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn executable_permissions_are_opt_in_and_fence_existing_revisions() {
    use crate::services::ad::patches::edit_policy;
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let router = super::super::super::web_router().with_state(state);
    let files = [
        ("Dockerfile", 0o644, "FROM scratch"),
        ("contracts/Setup.sol", 0o644, "setup"),
        ("contracts/FeePool.sol", 0o644, "original"),
        ("contracts/run", 0o755, "run"),
    ];
    let starter = archive(&files);
    let tree = PatchManifest::from_zip(&starter).unwrap().tree_id();
    sqlx::query(r#"UPDATE "AdPatchStarters" SET archive=$1,tree_id=$2 WHERE challenge_id=10"#)
        .bind(&starter)
        .bind(&tree)
        .execute(&db.pool)
        .await
        .unwrap();
    let policy = |preserve| {
        edit_policy::projection(
            PatchManifest::from_zip(&starter).unwrap(),
            "contracts",
            &["contracts/Setup.sol".into()],
            preserve,
        )
        .unwrap()
    };
    assert!(edit_policy::store(&db.pool, 10, &tree, &policy(false))
        .await
        .unwrap());
    let mut modified = files;
    modified[2].1 = 0o755;
    let legacy = archive(&modified);
    preview(&router, &user, &legacy, true).await;
    assert_eq!(
        history::save(&router, &user, 0, &legacy).await.status(),
        StatusCode::OK
    );
    assert!(edit_policy::store(&db.pool, 10, &tree, &policy(true))
        .await
        .unwrap());
    let info = request(
        &router,
        "GET",
        10,
        "patch-preview",
        Some(&user),
        Body::empty(),
    )
    .await;
    let info: serde_json::Value =
        serde_json::from_slice(&to_bytes(info.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(info["patchPolicy"]["preserveExecutablePermissions"], true);
    // A previously saved mode change is no longer buildable or activatable.
    // The latest diff may be empty; the immutable starter still owns the modes.
    let permitted: bool = sqlx::query_scalar(r#"SELECT EXISTS(SELECT 1 FROM "AdPatchPermittedRevisions" WHERE service_id=20 AND revision=1)"#)
        .fetch_one(&db.pool).await.unwrap();
    assert!(!permitted);
    // Re-admission uses the same policy, even for a revision saved before opt-in.
    sqlx::query(r#"DELETE FROM "AdPatchBuilds" WHERE service_id=20"#)
        .execute(&db.pool)
        .await
        .unwrap();
    let commit: String = sqlx::query_scalar(
        r#"SELECT commit_id FROM "AdPatchRevisions" WHERE service_id=20 AND revision=1"#,
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let retry = request(
        &router,
        "POST",
        10,
        &format!("patch-revisions/1/build?service=20&commit={commit}"),
        Some(&user),
        Body::empty(),
    )
    .await;
    assert_eq!(retry.status(), StatusCode::BAD_REQUEST);
    preview(&router, &user, &legacy, false).await;
    let mut invalid = vec![modified.to_vec()];
    modified[2].2 = "content and mode changed";
    invalid.push(modified.to_vec());
    modified = files;
    modified[3].1 = 0o644;
    invalid.push(modified.to_vec());
    let mut added = files.to_vec();
    added.push(("contracts/new", 0o755, "new executable"));
    invalid.push(added);
    modified = files;
    modified[3].0 = "contracts/renamed";
    invalid.push(modified.to_vec());
    modified = files;
    modified[1].1 = 0o755;
    invalid.push(modified.to_vec());
    for candidate in invalid {
        let zip = archive(&candidate);
        preview(&router, &user, &zip, false).await;
        assert_eq!(
            history::save(&router, &user, 1, &zip).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let mut valid = files.to_vec();
    valid[2].2 = "patched";
    valid[3].2 = "updated executable content";
    valid.push(("contracts/new", 0o644, "new non-executable"));
    preview(&router, &user, &archive(&valid), true).await;
    assert_eq!(
        history::save(&router, &user, 1, &archive(&valid))
            .await
            .status(),
        StatusCode::OK
    );
    // Deletions and non-executable renames remain within the editable policy.
    valid.remove(3);
    valid[2].0 = "contracts/Renamed.sol";
    preview(&router, &user, &archive(&valid), true).await;
    // Turning the option off restores the existing policy, without rewriting history.
    assert!(edit_policy::store(&db.pool, 10, &tree, &policy(false))
        .await
        .unwrap());
    preview(&router, &user, &legacy, true).await;
    let count: i64 =
        sqlx::query_scalar(r#"SELECT count(*) FROM "AdPatchRevisions" WHERE service_id=20"#)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(count, 2);
    db.close().await;
}
