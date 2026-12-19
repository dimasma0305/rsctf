use std::io::{Cursor, Read};

use super::super::{import_manifest, import_repository_snapshot_manifest, ImportPolicy};
use super::repository_fixture::{repository_fixture, RepositoryFixture};

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn repository_registers_starter_from_src_and_pins_initial_image() {
    let RepositoryFixture {
        test_db,
        state,
        root,
        binding,
        game,
        ..
    } = repository_fixture().await;
    let package = root
        .join("repos")
        .join(binding.id.to_string())
        .join("event/starter");
    let src = package.join("src");
    tokio::fs::create_dir_all(&src).await.unwrap();
    let manifest = package.join("challenge.yaml");
    let source = format!("binding/{}/event/starter/challenge.yaml", binding.id);
    tokio::fs::write(
        &manifest,
        "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  zip:\n    patchPolicy:\n      editableDirectory: editable\n      protectedFiles: [editable/locked.txt]\n",
    )
    .await
    .unwrap();
    tokio::fs::write(src.join("Dockerfile"), b"FROM scratch\n")
        .await
        .unwrap();
    let banner = src.join("banner.txt");
    tokio::fs::create_dir(src.join("editable")).await.unwrap();
    tokio::fs::write(src.join("editable/locked.txt"), "fixed")
        .await
        .unwrap();
    tokio::fs::write(src.join("editable/team.txt"), "editable")
        .await
        .unwrap();
    tokio::fs::write(&banner, b"original").await.unwrap();
    let import = || {
        import_repository_snapshot_manifest(
            &state,
            game.id,
            &manifest,
            ImportPolicy::Trusted,
            binding.id,
            &source,
        )
    };
    assert!(
        import_manifest(&state, game.id, &manifest, ImportPolicy::Trusted)
            .await
            .is_err()
    );
    let first = import().await.unwrap();
    assert!(first.created && first.build_queued);
    let read_starter = || {
        sqlx::query_as::<_, (Vec<u8>, Option<String>, bool)>(
            r#"SELECT archive,runtime_image_ref,awaiting_image_build FROM "AdPatchStarters" WHERE challenge_id=$1"#,
        )
        .bind(first.challenge_id)
        .fetch_one(state.pg())
    };
    let (initial, image, awaiting) = read_starter().await.unwrap();
    assert!(image.is_none() && awaiting);
    let source_manifest = tokio::fs::read_to_string(&manifest).await.unwrap();
    let enabled = source_manifest.replace(
        "      editableDirectory:",
        "      preserveExecutablePermissions: true\n      editableDirectory:",
    );
    tokio::fs::write(&manifest, &enabled).await.unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    let modes: serde_json::Value = sqlx::query_scalar(
        r#"SELECT edit_policy->'fileModes' FROM "AdPatchStarters" WHERE challenge_id=$1"#,
    )
    .bind(first.challenge_id)
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(modes["editable/team.txt"], 0o644);
    assert_eq!(modes["Dockerfile"], 0o644);
    assert_eq!(read_starter().await.unwrap().0, initial);
    let recipe_manifest = enabled.replace(
        "  zip:\n",
        "  zip:\n    buildDockerfile: |\n      FROM rsctf-starter\n      COPY editable/ /app/\n",
    );
    tokio::fs::write(&manifest, &recipe_manifest).await.unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    let recipe: Option<String> = sqlx::query_scalar(
        r#"SELECT build_dockerfile FROM "AdPatchStarters" WHERE challenge_id=$1"#,
    )
    .bind(first.challenge_id)
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(
        recipe.as_deref(),
        Some("FROM rsctf-starter\nCOPY editable/ /app/\n")
    );
    tokio::fs::write(
        &manifest,
        recipe_manifest.replace("FROM rsctf-starter", "FROM unapproved/image"),
    )
    .await
    .unwrap();
    assert!(import().await.is_err());
    let mut zip = zip::ZipArchive::new(Cursor::new(&initial)).unwrap();
    let mut contents = Vec::new();
    zip.by_name("banner.txt")
        .unwrap()
        .read_to_end(&mut contents)
        .unwrap();
    assert_eq!(contents, b"original");
    assert!(zip.by_name("Dockerfile").is_ok());
    tokio::fs::write(src.join("editable/locked.txt"), "changed")
        .await
        .unwrap();
    let nested = "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  zip:\n    starterZipDownloadAccess: always\n    patchPolicy:\n      editableDirectory: editable\n      protectedFiles: [editable/locked.txt]\n";
    tokio::fs::write(&manifest, nested).await.unwrap();
    assert!(import().await.is_err(), "policy must match pinned starter");
    let settings = sqlx::query_as::<_, (bool, Option<serde_json::Value>)>(
        r#"SELECT allow_starter_download,edit_policy FROM "AdPatchStarters" WHERE challenge_id=$1"#,
    )
    .bind(first.challenge_id)
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert!(!settings.0);
    let policy = settings.1.expect("repository policy installed");
    assert_eq!(policy["directory"], "editable");
    assert!(policy["protected"].get("editable/locked.txt").is_some());
    assert!(policy["protected"].get("Dockerfile").is_some());
    assert!(policy["protected"].get("editable/team.txt").is_none());
    tokio::fs::remove_dir_all(src.join("editable"))
        .await
        .unwrap();
    tokio::fs::write(&manifest, "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  zip: {}\n").await.unwrap();
    tokio::fs::write(&banner, b"new").await.unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    assert_eq!(read_starter().await.unwrap().0, initial);
    let access = || {
        sqlx::query_as::<_, (bool, bool)>(r#"SELECT zip_patch_enabled,allow_starter_download FROM "AdPatchStarters" WHERE challenge_id=$1"#)
            .bind(first.challenge_id)
            .fetch_one(state.pg())
    };
    assert_eq!(access().await.unwrap(), (true, false));
    tokio::fs::write(
        &manifest,
        "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  zip:\n    starterZipDownloadAccess: afterPatchUnlock\n    shareDeployedZips: false\n",
    )
    .await.unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    let gated = sqlx::query_as::<_, (bool, bool)>(
        r#"SELECT starter_download_after_unlock,share_deployed_zips FROM "AdPatchStarters" WHERE challenge_id=$1"#,
    )
    .bind(first.challenge_id)
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(gated, (true, false));
    assert_eq!(read_starter().await.unwrap().0, initial);
    tokio::fs::write(
        &manifest,
        "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  zipPatch: false\n  allowStarterDownload: true\n",
    )
    .await
    .unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    assert_eq!(access().await.unwrap(), (false, true));
    assert_eq!(read_starter().await.unwrap().0, initial);
    sqlx::query(r#"UPDATE "GameChallenges" SET build_status=$2,build_image_digest=$3 WHERE id=$1"#)
        .bind(first.challenge_id)
        .bind(crate::utils::enums::ChallengeBuildStatus::Success as i16)
        .bind("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        .execute(state.pg())
        .await
        .unwrap();
    let (_, image, awaiting) = read_starter().await.unwrap();
    assert!(image.is_some() && !awaiting);
    tokio::fs::write(
        &manifest,
        "name: Hosted starter fixture\ntype: AttackDefense\ncontainer:\n  exposePort: 8080\nad:\n  allowEgress: true\n  allowSelfReset: false\n  ssh:\n    serviceHostedBy: team\n",
    ).await.unwrap();
    assert_eq!(import().await.unwrap().challenge_id, first.challenge_id);
    let shared = sqlx::query_as::<_, (bool,bool,bool)>(
        r#"SELECT ad_allow_egress,ad_allow_self_reset,ad_self_hosted FROM "GameChallenges" WHERE id=$1"#,
    ).bind(first.challenge_id).fetch_one(state.pg()).await.unwrap();
    assert_eq!(shared, (true, false, true));
    assert_eq!(access().await.unwrap(), (false, false));
    assert_eq!(read_starter().await.unwrap().0, initial);
    drop(state);
    test_db.close().await;
    tokio::fs::remove_dir_all(root).await.unwrap();
}
