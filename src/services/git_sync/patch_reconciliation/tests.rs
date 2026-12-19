#![cfg(test)]

use super::*;
use crate::services::git_sync::{
    self,
    tests::repository_fixture::{repository_fixture, RepositoryFixture},
};
use crate::utils::enums::Role;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use tower::ServiceExt;

const YAML: &str = "name: Hosted patch fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  allowEgress: false\n  zip:\n    starterZipDownloadAccess: afterPatchUnlock\n    buildDockerfile: |\n      FROM rsctf-starter\n      COPY contracts/ /app/\n    patchPolicy:\n      editableDirectory: contracts\n      protectedFiles: [contracts/Setup.sol]\n";

struct Fixture {
    repo: RepositoryFixture,
    challenge: i32,
    admin: CurrentUser,
    package: std::path::PathBuf,
}

async fn fixture() -> Fixture {
    let repo = repository_fixture().await;
    let package = repo
        .root
        .join("repos")
        .join(repo.binding.id.to_string())
        .join("event/patch");
    tokio::fs::create_dir_all(package.join("src/contracts"))
        .await
        .unwrap();
    tokio::fs::write(package.join("challenge.yaml"), YAML)
        .await
        .unwrap();
    for (path, content) in [
        ("Dockerfile", "FROM scratch\n"),
        ("contracts/Setup.sol", "protected"),
        ("contracts/FeePool.sol", "editable"),
    ] {
        tokio::fs::write(package.join("src").join(path), content)
            .await
            .unwrap();
    }
    let imported = git_sync::import_repository_snapshot_manifest(
        &repo.state,
        repo.game.id,
        &package.join("challenge.yaml"),
        git_sync::ImportPolicy::Trusted,
        repo.binding.id,
        &format!("binding/{}/event/patch/challenge.yaml", repo.binding.id),
    )
    .await
    .unwrap();
    let admin = CurrentUser {
        id: uuid::Uuid::new_v4(),
        name: "admin".into(),
        role: Role::Admin,
        security_stamp: "stamp".into(),
    };
    sqlx::query(r#"INSERT INTO "AspNetUsers" (id,user_name,email_confirmed,phone_number_confirmed,two_factor_enabled,
        lockout_enabled,access_failed_count,role,ip,last_signed_in_utc,last_visited_utc,register_time_utc,
        bio,real_name,std_number,exercise_visible,security_stamp)
        VALUES($1,'admin',true,false,false,false,0,$2,'',now(),now(),now(),'','','',true,'stamp')"#)
        .bind(admin.id).bind(Role::Admin as i16).execute(repo.state.pg()).await.unwrap();
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour', ad_scoring_start_round=1 WHERE id=$1"#)
        .bind(repo.game.id).execute(repo.state.pg()).await.unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=true WHERE id=$1"#)
        .bind(imported.challenge_id)
        .execute(repo.state.pg())
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "RepoBindings" SET scan_outcome='PolicyBlocked',blocked_commit_sha=$2 WHERE id=$1"#)
        .bind(repo.binding.id).bind("a".repeat(40)).execute(repo.state.pg()).await.unwrap();
    tokio::fs::write(package.join("challenge.yaml"), enabled())
        .await
        .unwrap();
    Fixture {
        repo,
        challenge: imported.challenge_id,
        admin,
        package,
    }
}

fn enabled() -> String {
    YAML.replace(
        "      editableDirectory:",
        "      preserveExecutablePermissions: true\n      editableDirectory:",
    )
    .replace(
        "afterPatchUnlock",
        "afterPatchUnlock\n    shareDeployedZips: false",
    )
}

async fn snapshot(f: &Fixture) -> git_sync::CheckoutSnapshot {
    let dest = f
        .repo
        .root
        .join("repos")
        .join(f.repo.binding.id.to_string());
    git_sync::lock_checkout_distributed(f.repo.state.pg(), &dest)
        .await
        .unwrap()
        .immutable_snapshot(&dest, f.repo.binding.id)
        .await
        .unwrap()
}

async fn inspect(f: &Fixture, apply: Option<ApplyRequest>) -> AppResult<Preview> {
    let state = data::load(
        &mut f.repo.state.pg().acquire().await.unwrap(),
        f.repo.binding.id,
        f.challenge,
    )
    .await?;
    let snapshot = snapshot(f).await;
    let result = from_snapshot(
        &f.repo.state,
        &f.admin,
        state,
        &snapshot,
        "a".repeat(40),
        apply,
    )
    .await;
    snapshot.cleanup().await.unwrap();
    result
}

fn request(preview: &Preview) -> ApplyRequest {
    ApplyRequest {
        source_commit: preview.source_commit.clone(),
        expected_revision: preview.expected_revision.clone(),
    }
}

async fn retained(f: &Fixture) -> serde_json::Value {
    let mut values = serde_json::Map::new();
    for table in [
        "Games",
        "GameChallenges",
        "AdTeamServices",
        "AdPatchRevisions",
        "AdPatchCandidates",
        "AdPatchCandidateChunks",
        "AdPatchSourceTrees",
        "AdPatchSourceBlobs",
        "AdPatchBuilds",
        "AdPatchUnlocks",
        "AdFlags",
        "AdCheckResults",
        "AdRounds",
        "BuildRecords",
        "ControlPlaneJobs",
        "RepoBindings",
    ] {
        let value: serde_json::Value = sqlx::query_scalar(&format!(r#"SELECT coalesce(jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)::text),'[]'::jsonb) FROM "{table}" t"#))
            .fetch_one(f.repo.state.pg()).await.unwrap();
        values.insert(table.into(), value);
    }
    values.into()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_patch_reconciliation_is_atomic_preserves_artifacts_and_rejects_stale_previews() {
    let f = fixture().await;
    seed_live_artifacts(&f).await;
    let retained_before = retained(&f).await;
    let ordinary = git_sync::import_repository_snapshot_manifest(
        &f.repo.state,
        f.repo.game.id,
        &f.package.join("challenge.yaml"),
        git_sync::ImportPolicy::Trusted,
        f.repo.binding.id,
        &format!("binding/{}/event/patch/challenge.yaml", f.repo.binding.id),
    )
    .await;
    assert_eq!(ordinary.err().unwrap().status(), StatusCode::CONFLICT);
    let before: serde_json::Value = sqlx::query_scalar(r#"SELECT to_jsonb(s)-'edit_policy'-'build_dockerfile'-'allow_starter_download'-'starter_download_after_unlock'-'share_deployed_zips' FROM "AdPatchStarters" s WHERE challenge_id=$1"#)
        .bind(f.challenge).fetch_one(f.repo.state.pg()).await.unwrap();
    let preview = inspect(&f, None).await.unwrap();
    assert!(preview.current.share_deployed_zips);
    assert!(!preview.proposed.share_deployed_zips);
    assert!(preview
        .proposed
        .patch_policy
        .as_ref()
        .unwrap()
        .get("fileModes")
        .is_some());
    assert!(preview
        .current
        .patch_policy
        .as_ref()
        .unwrap()
        .get("fileModes")
        .is_none());
    assert_eq!(retained(&f).await, retained_before);
    let stale = request(&preview);
    inspect(&f, Some(request(&preview))).await.unwrap();
    assert_eq!(
        inspect(&f, Some(stale)).await.err().unwrap().status(),
        StatusCode::CONFLICT
    );
    assert!(!inspect(&f, None).await.unwrap().current.share_deployed_zips);
    let after: serde_json::Value = sqlx::query_scalar(r#"SELECT to_jsonb(s)-'edit_policy'-'build_dockerfile'-'allow_starter_download'-'starter_download_after_unlock'-'share_deployed_zips' FROM "AdPatchStarters" s WHERE challenge_id=$1"#)
        .bind(f.challenge).fetch_one(f.repo.state.pg()).await.unwrap();
    assert_eq!(after, before);
    assert_eq!(retained(&f).await, retained_before);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            r#"SELECT count(*) FROM "Logs" WHERE logger='PatchSettingsReconciliation'"#
        )
        .fetch_one(f.repo.state.pg())
        .await
        .unwrap(),
        1
    );
    assert!(
        crate::services::challenge_mutations::ad_epoch_definition_locked(
            &mut f.repo.state.pg().acquire().await.unwrap(),
            f.repo.game.id
        )
        .await
        .unwrap()
    );
    assert_policy(&f).await;
    // A real concurrent write after preparation is detected at publication,
    // not only when comparing the caller's token before taking the locks.
    let snapshot = data::load(
        &mut f.repo.state.pg().acquire().await.unwrap(),
        f.repo.binding.id,
        f.challenge,
    )
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "AdPatchStarters" SET allow_starter_download=NOT allow_starter_download WHERE challenge_id=$1"#)
        .bind(f.challenge).execute(f.repo.state.pg()).await.unwrap();
    assert_eq!(
        data::publish(&f.repo.state, &f.admin, &snapshot, &preview)
            .await
            .err()
            .unwrap()
            .status(),
        StatusCode::CONFLICT
    );
    let state = data::load(
        &mut f.repo.state.pg().acquire().await.unwrap(),
        f.repo.binding.id,
        f.challenge,
    )
    .await
    .unwrap();
    let (one, two) = tokio::join!(
        data::publish(&f.repo.state, &f.admin, &state, &preview),
        data::publish(&f.repo.state, &f.admin, &state, &preview),
    );
    assert_ne!(one.is_ok(), two.is_ok(), "only one publication may win");
    let failure = one.err().or_else(|| two.err()).unwrap();
    assert!(matches!(
        failure.status(),
        StatusCode::CONFLICT | StatusCode::SERVICE_UNAVAILABLE
    ));
    assert_eq!(retained(&f).await, retained_before);
    // Audit and policy publication share the same transaction.
    let next = inspect(&f, None).await.unwrap();
    sqlx::raw_sql(r#"CREATE FUNCTION reject_patch_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'audit failure'; END $$;
        CREATE TRIGGER reject_patch_audit BEFORE INSERT ON "Logs" FOR EACH ROW EXECUTE FUNCTION reject_patch_audit();"#)
        .execute(f.repo.state.pg()).await.unwrap();
    assert_eq!(
        inspect(&f, Some(request(&next)))
            .await
            .err()
            .unwrap()
            .status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let unchanged = inspect(&f, None).await.unwrap();
    assert_eq!(unchanged.expected_revision, next.expected_revision);
    f.repo.test_db.close().await;
    tokio::fs::remove_dir_all(f.repo.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn reconciliation_rejects_mixed_source_recipe_policy_and_revoked_admin() {
    let f = fixture().await;
    let before = retained(&f).await;
    for yaml in [
        enabled().replace("exposePort: 8080", "exposePort: 9090"),
        enabled().replace("allowEgress: false", "allowEgress: true"),
        format!("{}difficulty: 42\n", enabled()),
        enabled().replace("FROM rsctf-starter", "FROM unapproved/image"),
        enabled().replace("editableDirectory: contracts", "editableDirectory: absent"),
    ] {
        tokio::fs::write(f.package.join("challenge.yaml"), yaml)
            .await
            .unwrap();
        assert!(inspect(&f, None).await.is_err());
        assert_eq!(retained(&f).await, before);
    }
    tokio::fs::write(f.package.join("challenge.yaml"), enabled())
        .await
        .unwrap();
    tokio::fs::write(f.package.join("src/contracts/FeePool.sol"), "changed")
        .await
        .unwrap();
    assert!(inspect(&f, None).await.is_err());
    tokio::fs::write(f.package.join("src/contracts/FeePool.sol"), "editable")
        .await
        .unwrap();
    // Even when the retained package matches, a separately replaced starter
    // cannot authorize this repository's policy.
    let tree: String =
        sqlx::query_scalar(r#"SELECT tree_id FROM "AdPatchStarters" WHERE challenge_id=$1"#)
            .bind(f.challenge)
            .fetch_one(f.repo.state.pg())
            .await
            .unwrap();
    sqlx::query(r#"UPDATE "AdPatchStarters" SET tree_id=$2 WHERE challenge_id=$1"#)
        .bind(f.challenge)
        .bind("f".repeat(64))
        .execute(f.repo.state.pg())
        .await
        .unwrap();
    assert!(inspect(&f, None).await.is_err());
    sqlx::query(r#"UPDATE "AdPatchStarters" SET tree_id=$2 WHERE challenge_id=$1"#)
        .bind(f.challenge)
        .bind(tree)
        .execute(f.repo.state.pg())
        .await
        .unwrap();
    let preview = inspect(&f, None).await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$2 WHERE id=$1"#)
        .bind(f.admin.id)
        .bind(Role::User as i16)
        .execute(f.repo.state.pg())
        .await
        .unwrap();
    assert_eq!(
        inspect(&f, Some(request(&preview)))
            .await
            .err()
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(retained(&f).await, before);
    f.repo.test_db.close().await;
    tokio::fs::remove_dir_all(f.repo.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn reconciliation_api_requires_administrator_and_valid_review_identity() {
    let f = fixture().await;
    let router = crate::controllers::admin::router().with_state(f.repo.state.clone());
    for operation in ["preview", "apply"] {
        for role in [None, Some(Role::User), Some(Role::Monitor)] {
            let mut req = Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/admin/repobindings/{}/challenges/{}/patch-settings/{operation}",
                    f.repo.binding.id, f.challenge
                ))
                .header(
                    "x-real-ip",
                    std::net::Ipv6Addr::from(uuid::Uuid::new_v4().as_u128()).to_string(),
                )
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap();
            if let Some(role) = role {
                req.extensions_mut().insert(CurrentUser {
                    role,
                    ..f.admin.clone()
                });
            }
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
                    std::net::Ipv6Addr::from(uuid::Uuid::new_v4().as_u128()).into(),
                    12345,
                )));
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(
                response.status(),
                if role.is_none() {
                    StatusCode::UNAUTHORIZED
                } else {
                    StatusCode::FORBIDDEN
                }
            );
        }
    }
    let mut req = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/admin/repobindings/{}/challenges/{}/patch-settings/apply",
            f.repo.binding.id, f.challenge
        ))
        .header(
            "x-real-ip",
            std::net::Ipv6Addr::from(uuid::Uuid::new_v4().as_u128()).to_string(),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            r#"{"sourceCommit":"main","expectedRevision":"stale"}"#,
        ))
        .unwrap();
    req.extensions_mut().insert(f.admin.clone());
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            std::net::Ipv6Addr::from(uuid::Uuid::new_v4().as_u128()).into(),
            12345,
        )));
    let response = router.oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    assert!(body["title"].as_str().unwrap().contains("preview identity"));
    f.repo.test_db.close().await;
    tokio::fs::remove_dir_all(f.repo.root).await.unwrap();
}

mod artifacts;
use artifacts::{assert_policy, seed_live_artifacts};
