#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

pub(crate) async fn run_native_pass(state: &SharedState) {
    super::run_pass(state).await.unwrap();
}

pub(crate) async fn exercise_failure(state: &SharedState) {
    assert!(!local_runtime(state, None, Some("unsupported-runtime")));
    let pool = state.pg();
    let mut db = pool.acquire().await.unwrap().detach();
    assert!(queue::register(&mut db, 10).await.unwrap());
    let job = queue::claim(&mut db, 10).await.unwrap().unwrap();
    let (stop, rx) = watch::channel(false);
    let writer = crate::services::error_inbox::start(state, rx);
    report_failure(state, 10, &job, Failure::Base, Duration::from_millis(321));
    queue::fail(&mut db, &job, Failure::Base, Duration::ZERO)
        .await
        .unwrap();
    let context: serde_json::Value = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let row = sqlx::query_scalar(
                r#"SELECT o.context FROM "ErrorOccurrences" o JOIN "ErrorIssues" i ON i.id=o.issue_id
                   JOIN "AdPatchBuilds" b ON b.attempt=o.id WHERE o.id=$1 AND i.source='Build'
                   AND i.code='BaseUnavailable' AND b.failure_code=i.code AND b.status='Failed'"#,
            ).bind(job.attempt).fetch_optional(pool).await.unwrap();
            if let Some(context) = row {
                break context;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    assert_eq!(context["gameId"], 1);
    assert_eq!(context["challengeId"], 10);
    assert_eq!(context["jobId"], job.attempt.to_string());
    assert_eq!(context["trace"]["serviceId"], job.service_id);
    assert_eq!(context["trace"]["revision"], job.revision);
    assert_eq!(context["trace"]["elapsedMs"], 321);
    stop.send_replace(true);
    writer.await.unwrap();
    db.close().await.unwrap();
}

fn budget() -> oci::Budget {
    oci::Budget {
        archive: limits::MAX_ARCHIVE_BYTES,
        expanded: 4096 * limits::MIB,
        oversized: Failure::OutputTooLarge,
    }
}
fn base_layout(bytes: &[u8], expected: &str) -> Result<(Vec<u8>, String), Failure> {
    let image = archive::base_layout(spool::Spool::from_bytes(bytes), expected, budget())?;
    Ok((image.archive.bytes(), image.manifest))
}
fn verify(bytes: Vec<u8>) -> Result<archive::Image, Failure> {
    archive::verify(spool::Spool::from_bytes(&bytes), budget())
}
fn for_import(image: &archive::Image, tag: &str) -> Result<Vec<u8>, Failure> {
    Ok(archive::for_import(image, tag, budget())?.bytes())
}

#[test]
fn recipe_accepts_only_organizer_approved_base_and_prior_stages() {
    for recipe in [
        "FROM rsctf-starter\nRUN make",
        "FROM rsctf-starter AS build\nFROM scratch\nCOPY --from=build /out /out",
    ] {
        assert!(archive::validate_recipe(recipe.as_bytes()).is_ok());
    }
    for recipe in [
        "FROM ubuntu",
        "ARG BASE=ubuntu\nFROM $BASE",
        "# syntax=docker/dockerfile:1\nFROM rsctf-starter",
        "# escape=`\nFROM rsctf-starter",
        "FROM rsctf-starter AS good\nFROM private/image",
        "RUN true",
        "FROM --platform=linux/amd64 ubuntu",
    ] {
        assert_eq!(
            archive::validate_recipe(recipe.as_bytes()),
            Err(Failure::Recipe)
        );
    }
}

#[test]
fn managed_runner_is_offline_bounded_and_has_no_host_mounts_or_credentials() {
    let config = runner::configuration(
        true,
        uuid::Uuid::nil(),
        limits::Limits::default(),
        limits::Limits::default().resources(0, 0, 0).unwrap(),
    );
    assert_eq!(config.user.as_deref(), Some("1000:1000"));
    let host = config.host_config.unwrap();
    assert_eq!(host.network_mode.as_deref(), Some("none"));
    assert_eq!(host.privileged, Some(false));
    assert_eq!(host.readonly_rootfs, Some(true));
    assert!(host.binds.is_none() && host.mounts.is_none());
    assert_eq!(host.memory, host.memory_swap);
    assert_eq!(host.nano_cpus, Some(2_000_000_000));
    assert_eq!(host.pids_limit, Some(512));
    let work = &host.tmpfs.as_ref().unwrap()["/work"];
    for option in ["exec", "nosuid", "nodev", "size=8589934592"] {
        assert!(work.split(',').any(|value| value == option));
    }
    let log = host.log_config.unwrap();
    assert_eq!(log.typ.as_deref(), Some("local"));
    let options = log.config.unwrap();
    assert_eq!(options.get("max-file").map(String::as_str), Some("1"));
    assert_eq!(options.get("max-size").map(String::as_str), Some("64k"));
    assert_eq!(options.get("compress").map(String::as_str), Some("false"));
    assert!(config
        .env
        .unwrap()
        .iter()
        .all(|v| !v.contains("DATABASE") && !v.contains("DOCKER")));
    assert!(host
        .security_opt
        .unwrap()
        .contains(&"apparmor=rsctf-patch-builder".into()));
    let script = include_str!("build.sh");
    assert!(!script.contains("--oci-worker-no-process-sandbox"));
    assert!(script.contains("--oci-worker-snapshotter=\"$RSCTF_SNAPSHOTTER\""));
    assert_eq!(limits::Limits::default().snapshotter.name(), "overlayfs");
    let native: limits::Limits = serde_json::from_str(r#"{"snapshotter":"native"}"#).unwrap();
    assert_eq!(native.snapshotter.name(), "native");
    assert!(serde_json::from_str::<limits::Limits>(r#"{"snapshotter":"other"}"#).is_err());
    assert!(script.contains("--local dockerfile=/work/recipe"));
    assert!(script.contains("force-network-mode=none"));
}

fn saved_image() -> (Vec<u8>, String) {
    saved_with_config(serde_json::json!({}))
}

#[test]
fn starter_and_candidate_archives_reject_flags_in_image_environment() {
    for config in [
        serde_json::json!({"Env":["RSCTF_FLAG=fixture"]}),
        serde_json::json!({"env":["RSCTF_FLAG_FILE=/flag", "RSCTF_FLAG="]}),
    ] {
        let (saved, id) = saved_with_config(config);
        assert!(matches!(base_layout(&saved, &id), Err(Failure::Image)));
    }
    let (saved, id) = saved_with_config(serde_json::json!({"Env":["RSCTF_FLAG_FILE=/flag"]}));
    assert!(base_layout(&saved, &id).is_ok());
}

#[test]
fn both_starter_and_candidate_archives_reject_declared_volumes() {
    for config in [
        serde_json::json!({"Volumes":{"/data":{}}}),
        serde_json::json!({"volumes":{"/tmp":{}}}),
    ] {
        let (saved, id) = saved_with_config(config);
        // base_layout repacks Docker exports and calls the same OCI verifier
        // as the worker uses on an untrusted candidate.
        assert!(matches!(
            base_layout(&saved, &id),
            Err(Failure::PersistentVolumes)
        ));
    }
}

fn saved_with_config(runtime: serde_json::Value) -> (Vec<u8>, String) {
    let mut layer = tar::Builder::new(Vec::new());
    archive::append(&mut layer, "version", b"starter", 0o644).unwrap();
    layer.finish().unwrap();
    let layer = layer.into_inner().unwrap();
    let config = serde_json::to_vec(&serde_json::json!({"os":"linux","architecture":"amd64",
        "rootfs":{"type":"layers","diff_ids":[archive::digest(&layer)]},"config":runtime}))
    .unwrap();
    let id = archive::digest(&config);
    let mut saved = tar::Builder::new(Vec::new());
    archive::append(&mut saved, "config.json", &config, 0o600).unwrap();
    archive::append(&mut saved, "layer.tar", &layer, 0o600).unwrap();
    archive::append(
        &mut saved,
        "manifest.json",
        br#"[{"Config":"config.json","Layers":["layer.tar"],"RepoTags":["organizer:approved"]}]"#,
        0o600,
    )
    .unwrap();
    saved.finish().unwrap();
    (saved.into_inner().unwrap(), id)
}

#[test]
fn oci_repacking_keeps_explicit_parent_directories_for_unprivileged_clients() {
    let (saved, expected) = saved_image();
    let (base, _) = base_layout(&saved, &expected).unwrap();
    let image = verify(base.clone()).unwrap();
    let imported = for_import(&image, "rsctf-patch/test:attempt").unwrap();
    for bytes in [base, image.archive.bytes(), imported] {
        let mut source = tar::Archive::new(std::io::Cursor::new(bytes));
        let mut directories = std::collections::BTreeSet::new();
        for entry in source.entries().unwrap() {
            let entry = entry.unwrap();
            let path = entry.path().unwrap().into_owned();
            if entry.header().entry_type().is_dir() {
                assert_eq!(entry.header().mode().unwrap(), 0o755);
                directories.insert(path);
            } else if path.starts_with("blobs") {
                for parent in path
                    .parent()
                    .unwrap()
                    .ancestors()
                    .filter(|p| !p.as_os_str().is_empty())
                {
                    assert!(
                        directories.contains(parent),
                        "implicit OCI parent {parent:?}"
                    );
                }
            }
        }
        assert!(directories.contains(std::path::Path::new("blobs/sha256")));
    }
}

#[test]
fn docker_schema_two_is_converted_only_after_binding_the_original_starter() {
    use std::io::Write;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(b"layer").unwrap();
    let layer = gzip.finish().unwrap();
    let config = serde_json::to_vec(&serde_json::json!({
        "os":"linux", "architecture":"amd64", "config":{},
        "rootfs":{"type":"layers","diff_ids":[archive::digest(b"layer")]}
    }))
    .unwrap();
    let descriptor = |bytes: &[u8], media: &str| {
        serde_json::json!({
            "mediaType":media,"digest":archive::digest(bytes),"size":bytes.len()
        })
    };
    let media = "application/vnd.docker.distribution.manifest.v2+json";
    let manifest = serde_json::to_vec(&serde_json::json!({
        "schemaVersion":2, "mediaType":media,
        "config":descriptor(&config,"application/vnd.docker.container.image.v1+json"),
        "layers":[descriptor(&layer,"application/vnd.docker.image.rootfs.diff.tar.gzip")]
    }))
    .unwrap();
    let index = serde_json::to_vec(&serde_json::json!({
        "schemaVersion":2,"manifests":[descriptor(&manifest,media)]
    }))
    .unwrap();
    let mut tar = tar::Builder::new(Vec::new());
    archive::append(&mut tar, "index.json", &index, 0o600).unwrap();
    archive::append(
        &mut tar,
        "oci-layout",
        br#"{"imageLayoutVersion":"1.0.0"}"#,
        0o600,
    )
    .unwrap();
    for bytes in [&manifest, &config, &layer] {
        let name = format!("blobs/sha256/{}", &archive::digest(bytes)[7..]);
        archive::append(&mut tar, &name, bytes, 0o600).unwrap();
    }
    let bytes = tar.into_inner().unwrap();
    assert!(verify(bytes.clone()).is_err());
    let original = archive::digest(&manifest);
    let (normalized, converted) = base_layout(&bytes, &original).unwrap();
    assert_ne!(converted, original);
    assert_eq!(verify(normalized).unwrap().config, archive::digest(&config));
    assert!(matches!(
        base_layout(&bytes, &converted),
        Err(Failure::Base)
    ));
    assert!(base_layout(&bytes, &archive::digest(&layer)).is_err());
}

#[test]
fn approved_base_is_hash_bound_and_output_is_repacked_without_untrusted_tags() {
    let (saved, expected) = saved_image();
    let (oci, manifest) = base_layout(&saved, &expected).unwrap();
    let image = verify(oci.clone()).unwrap();
    assert_eq!(image.config, expected);
    assert_eq!(image.manifest, manifest);
    assert!(base_layout(&oci, &manifest).is_ok());
    assert!(base_layout(&oci, &expected).is_ok());
    assert!(matches!(
        base_layout(&oci, &format!("sha256:{}", "c".repeat(64))),
        Err(Failure::Base)
    ));
    let tagged = for_import(&image, "rsctf-patch/test:attempt").unwrap();
    assert!(String::from_utf8_lossy(&tagged).contains("rsctf-patch/test:attempt"));
    let index = String::from_utf8_lossy(&tagged);
    assert!(index.contains(r#""io.containerd.image.name":"docker.io/rsctf-patch/test:attempt""#));
    assert!(index.contains(r#""org.opencontainers.image.ref.name":"attempt""#));
    let imported = verify(tagged).unwrap();
    assert_eq!(imported.manifest, image.manifest);
    assert_eq!(imported.config, image.config);
    assert!(base_layout(&saved, &format!("sha256:{}", "b".repeat(64))).is_err());
    let mut source = tar::Archive::new(std::io::Cursor::new(oci));
    let mut malicious = tar::Builder::new(Vec::new());
    for entry in source.entries().unwrap() {
        let mut entry = entry.unwrap();
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let name = entry.path().unwrap().to_str().unwrap().to_owned();
        if name == "manifest.json" {
            continue;
        }
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        if name == "index.json" {
            let mut index: serde_json::Value = serde_json::from_slice(&data).unwrap();
            index["manifests"][0]["annotations"] =
                serde_json::json!({"org.opencontainers.image.ref.name":"production:latest"});
            data = serde_json::to_vec(&index).unwrap();
        }
        archive::append(&mut malicious, &name, &data, 0o600).unwrap();
    }
    archive::append(
        &mut malicious,
        "manifest.json",
        br#"[{"RepoTags":["production:latest"]}]"#,
        0o600,
    )
    .unwrap();
    malicious.finish().unwrap();
    let verified = verify(malicious.into_inner().unwrap()).unwrap();
    assert!(!String::from_utf8_lossy(&verified.archive.bytes()).contains("production:latest"));
    assert_eq!(verified.config, expected);
}

#[test]
fn image_tampering_and_archive_links_are_rejected() {
    let (saved, expected) = saved_image();
    let (mut oci, _) = base_layout(&saved, &expected).unwrap();
    let index = oci.windows(7).position(|s| s == b"starter").unwrap();
    oci[index] = b'X';
    assert!(verify(oci).is_err());
    let mut tar = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    header.set_mode(0o777);
    header.set_link_name("/etc/passwd").unwrap();
    header.set_cksum();
    tar.append_data(&mut header, "index.json", std::io::empty())
        .unwrap();
    tar.finish().unwrap();
    assert!(verify(tar.into_inner().unwrap()).is_err());
}

#[test]
fn team_dockerfile_is_never_the_build_recipe() {
    use std::io::{Cursor, Seek, Write};
    let make_zip = |recipe: &[u8]| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("Dockerfile", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(recipe).unwrap();
        zip.finish().unwrap().into_inner()
    };
    let original = make_zip(b"FROM rsctf-starter\n");
    let patch = make_zip(b"FROM private/forbidden\nRUN false\n");
    let tree = super::super::PatchManifest::from_zip(&patch)
        .unwrap()
        .tree_id();
    let mut source = super::super::checkout::private_export_file().unwrap();
    source.write_all(&patch).unwrap();
    source.rewind().unwrap();
    let prepared = archive::context(
        source,
        queue::Inputs {
            archive: original,
            tree_id: tree,
            base: Some(format!("sha256:{}", "a".repeat(64))),
            container_image: None,
            archive_build: false,
            recipe: None,
            runtime_profile: None,
            container_id: None,
        },
    )
    .unwrap();
    assert_eq!(prepared.recipe, b"FROM rsctf-starter\n");
}

/// Uses the HTTP fixture's policy-checked revision and a real PostgreSQL lease.
pub(crate) async fn exercise_queue(pool: &sqlx::PgPool, request_id: uuid::Uuid) {
    use sqlx::Connection;
    let (saved, image_id) = saved_image();
    let (oci, _) = base_layout(&saved, &image_id).unwrap();
    let base = format!("registry.example/starter@sha256:{}", "a".repeat(64));
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_image_ref=$1 WHERE challenge_id=10"#)
        .bind(&base)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET ad_allow_self_reset=true WHERE id=10"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        r#"UPDATE "AdTeamServices" SET container_id='original',published_image_backend='original',
        published_image_ref=$1,host='127.0.0.1',port=1234 WHERE id=20"#,
    )
    .bind(&base)
    .execute(pool)
    .await
    .unwrap();
    let candidate = || runner::Candidate {
        local_id: image_id.clone(),
        image: verify(oci.clone()).unwrap(),
        daemon: "test-daemon".into(),
        base: base.clone(),
        recipe: None,
        elapsed_ms: 123,
    };
    let mut first = pool.acquire().await.unwrap().detach();
    assert_eq!(queue::next_challenge(&mut first).await.unwrap(), Some(10));
    assert!(queue::register(&mut first, 10).await.unwrap());
    let stale = queue::claim(&mut first, 10).await.unwrap().unwrap();
    assert_eq!(stale.error_request_id, Some(request_id));
    assert_eq!(
        stale.error_session_hash.as_deref(),
        Some("patch-test-session")
    );
    assert_eq!(stale.service_id, 20);
    assert_eq!(stale.game_id, 1);
    assert!(
        super::super::claimed_source(pool, stale.attempt, stale.claim)
            .await
            .is_ok()
    );
    let mut next = pool.acquire().await.unwrap().detach();
    assert!(!queue::register(&mut next, 10).await.unwrap());
    first.close().await.unwrap();
    // SQLx sends Terminate without waiting for PostgreSQL to release session locks.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !queue::register(&mut next, 10).await.unwrap() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("disconnected builder must release its lease");
    let recovered = queue::claim(&mut next, 10).await.unwrap().unwrap();
    assert_eq!(recovered.error_request_id, Some(request_id));
    assert_eq!(stale.attempt, recovered.attempt);
    assert_ne!(stale.claim, recovered.claim);
    assert!(
        super::super::claimed_source(pool, stale.attempt, stale.claim)
            .await
            .is_err()
    );
    assert!(queue::publish(&mut next, &stale, candidate())
        .await
        .is_err());
    let input = queue::inputs(&mut next, &recovered).await.unwrap();
    assert_eq!(input.base.as_deref(), Some(base.as_str()));
    let mut wrong = candidate();
    wrong.base = image_id.clone();
    assert!(queue::publish(&mut next, &recovered, wrong).await.is_err());
    let mut wrong = candidate();
    wrong.base = base.replace("/starter@", "/other@");
    assert!(queue::publish(&mut next, &recovered, wrong).await.is_err());
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_generation=1 WHERE challenge_id=10"#)
        .execute(pool)
        .await
        .unwrap();
    assert!(queue::publish(&mut next, &recovered, candidate())
        .await
        .is_err());
    assert!(queue::inputs(&mut next, &recovered).await.is_err());
    let recovered = queue::claim(&mut next, 10).await.unwrap().unwrap();
    queue::phase(&mut next, &recovered, "Verifying")
        .await
        .unwrap();
    queue::publish(&mut next, &recovered, candidate())
        .await
        .unwrap();
    let state: (String,String,i64)=sqlx::query_as(r#"SELECT b.status,c.local_daemon_id,b.elapsed_ms
        FROM "AdPatchBuilds" b JOIN "AdPatchCandidates" c USING(service_id,revision) WHERE b.service_id=20"#)
        .fetch_one(pool).await.unwrap();
    assert_eq!(state, ("Ready".into(), "test-daemon".into(), 123));
    for sql in [
        r#"UPDATE "AdPatchCandidates" SET local_image_ref=manifest_digest WHERE service_id=20"#,
        r#"UPDATE "AdPatchCandidates" SET local_image_ref=config_digest WHERE service_id=20"#,
    ] {
        assert_eq!(
            sqlx::query(sql)
                .execute(pool)
                .await
                .unwrap()
                .rows_affected(),
            1
        );
    }
    let invalid =
        sqlx::query(r#"UPDATE "AdPatchCandidates" SET local_image_ref=$1 WHERE service_id=20"#)
            .bind(format!("sha256:{}", "7".repeat(64)))
            .execute(pool)
            .await
            .unwrap_err();
    assert_eq!(
        invalid.as_database_error().unwrap().constraint(),
        Some("ad_patch_local_identity")
    );
    super::size_tests::database_image_limits(pool).await;
    let retained: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM "AdProtectedLocalImages" WHERE image_id=$1)"#,
    )
    .bind(&candidate().image.config)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(retained);
    // Saving/building has not published an endpoint or replaced a running image.
    let running: Option<String> =
        sqlx::query_scalar(r#"SELECT published_image_ref FROM "AdTeamServices" WHERE id=20"#)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(running.as_deref(), Some(base.as_str()));
    let activatable = || {
        sqlx::query_scalar::<_, bool>(
            r#"SELECT EXISTS(SELECT 1 FROM "AdPatchActivationTargets" WHERE service_id=20)"#,
        )
        .fetch_one(pool)
    };
    assert!(activatable().await.unwrap());
    // The same database gate runs at admission and before withdrawing the donor.
    sqlx::query(r#"UPDATE "AdTeamServices" SET last_reset_at=now(), deploy_available_at=now()+interval '30 seconds' WHERE id=20"#)
        .execute(pool).await.unwrap();
    assert!(!activatable().await.unwrap());
    sqlx::query(r#"UPDATE "AdTeamServices" SET deploy_available_at=clock_timestamp() WHERE id=20"#)
        .execute(pool)
        .await
        .unwrap();
    assert!(activatable().await.unwrap());
    // A completed maintenance base transition invalidates an otherwise Ready
    // candidate even if an older writer has not updated its status yet.
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_generation=2 WHERE challenge_id=10"#)
        .execute(pool)
        .await
        .unwrap();
    assert!(!activatable().await.unwrap());
    sqlx::query(r#"UPDATE "AdPatchStarters" SET edit_policy=jsonb_build_object('tree',tree_id,'directory','allowed','protected','{}'::jsonb) WHERE challenge_id=10"#)
        .execute(pool).await.unwrap();
    assert!(!activatable().await.unwrap());
    sqlx::query(r#"UPDATE "AdPatchStarters" SET edit_policy=NULL WHERE challenge_id=10"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchRevisions"(service_id,revision,tree_id,parent_id,commit_id,actor_id,created_at)
        SELECT service_id,2,tree_id,commit_id,repeat('e',64),actor_id,clock_timestamp()
        FROM "AdPatchRevisions" WHERE service_id=20 AND revision=1"#).execute(pool).await.unwrap();
    let mut tx = next.begin().await.unwrap();
    queue::enqueue(&mut tx, 20, 2).await.unwrap();
    tx.commit().await.unwrap();
    let newer = queue::claim(&mut next, 10).await.unwrap().unwrap();
    assert_eq!(newer.revision, 2);
    sqlx::raw_sql(
        r#"CREATE FUNCTION reject_candidate_chunk() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'fixture write failure'; END $$;
        CREATE TRIGGER reject_chunk BEFORE INSERT ON "AdPatchCandidateChunks"
        FOR EACH ROW EXECUTE FUNCTION reject_candidate_chunk();"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert!(queue::publish(&mut next, &newer, candidate())
        .await
        .is_err());
    let retained: i32 =
        sqlx::query_scalar(r#"SELECT revision FROM "AdPatchCandidates" WHERE service_id=20"#)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(retained, 1);
    sqlx::query(r#"DROP TRIGGER reject_chunk ON "AdPatchCandidateChunks""#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"DELETE FROM "AdPatchUnlocks" WHERE service_id=20"#)
        .execute(pool)
        .await
        .unwrap();
    assert!(
        super::super::claimed_source(pool, newer.attempt, newer.claim)
            .await
            .is_err()
    );
    assert!(queue::publish(&mut next, &newer, candidate())
        .await
        .is_err());
    queue::fail(
        &mut next,
        &newer,
        Failure::Source,
        Duration::from_millis(10),
    )
    .await
    .unwrap();
    let status: (String, Option<String>) = sqlx::query_as(
        r#"SELECT status,failure_code FROM "AdPatchBuilds" WHERE service_id=20 AND revision=2"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(status, ("Failed".into(), Some("SourceRejected".into())));
    // Rebuild saved source on the current generation. Claim inputs must use
    // the replacement base, and only the new publication may activate.
    let replacement_base = format!("sha256:{}", "d".repeat(64));
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_image_ref=$1,runtime_generation=3 WHERE challenge_id=10"#)
        .bind(&replacement_base).execute(pool).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES(20)"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "AdPatchBuilds" SET status='Queued',attempt=$1 WHERE service_id=20 AND revision=2"#)
        .bind(uuid::Uuid::new_v4()).execute(pool).await.unwrap();
    let rebuilt = queue::claim(&mut next, 10).await.unwrap().unwrap();
    assert_eq!(
        queue::inputs(&mut next, &rebuilt)
            .await
            .unwrap()
            .base
            .as_deref(),
        Some(replacement_base.as_str())
    );
    let mut current = candidate();
    current.base = replacement_base;
    queue::publish(&mut next, &rebuilt, current).await.unwrap();
    assert!(activatable().await.unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            r#"SELECT runtime_generation FROM "AdPatchBuilds" WHERE service_id=20 AND revision=2"#
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        3
    );
    next.close().await.unwrap();
}

#[test]
fn malformed_oci_and_external_descriptors_are_rejected() {
    assert!(verify(b"not an image".to_vec()).is_err());
    let mut tar = tar::Builder::new(Vec::new());
    archive::append(&mut tar,"index.json",br#"{"manifests":[{"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":0,"urls":["https://example.invalid"]}]}"#,0o600).unwrap();
    tar.finish().unwrap();
    assert!(verify(tar.into_inner().unwrap()).is_err());
}
