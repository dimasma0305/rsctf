#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::services::{
    container::{ContainerInfo, ContainerManager, ContainerSpec, ContainerStatus},
    control_jobs::{self, ControlJobKind},
};
use crate::utils::error::{AppError, AppResult};
use serde_json::{json, Value};
use std::{
    io::{Cursor, Write},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use uuid::Uuid;

#[derive(Default)]
struct Runtime {
    destroys: AtomicUsize,
    pulls: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl ContainerManager for Runtime {
    async fn check_ad_approved_image(&self, image: &str) -> AppResult<()> {
        assert!(crate::services::challenge_images::is_repository_digest(
            image
        ));
        Ok(())
    }
    async fn check_ad_runtime(&self, _id: &str) -> AppResult<()> {
        Ok(())
    }
    async fn pull_image(&self, image: &str) -> AppResult<()> {
        self.pulls.lock().unwrap().push(image.to_owned());
        Err(AppError::unavailable("injected reset preflight failure"))
    }
    async fn create(&self, _: ContainerSpec) -> AppResult<ContainerInfo> {
        Err(AppError::internal("unexpected create during maintenance"))
    }
    async fn destroy(&self, _: &str) -> AppResult<()> {
        if self.destroys.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(AppError::unavailable(
                "injected second-service teardown failure",
            ));
        }
        Ok(())
    }
    async fn query(&self, _: &str) -> AppResult<ContainerStatus> {
        Err(AppError::not_found("fixture runtime"))
    }
}

fn image(marker: char) -> String {
    format!(
        "registry.example/organizer/service@sha256:{}",
        marker.to_string().repeat(64)
    )
}

pub(super) fn starter() -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("Dockerfile", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"FROM rsctf-starter\n").unwrap();
    zip.finish().unwrap().into_inner()
}

pub(super) async fn evidence(pool: &sqlx::PgPool) -> Value {
    sqlx::query_scalar(
        r#"SELECT jsonb_build_array(
      (SELECT jsonb_agg(to_jsonb(f) ORDER BY id) FROM "AdFlags" f),
      (SELECT jsonb_agg(to_jsonb(c) ORDER BY id) FROM "AdCheckResults" c),
      (SELECT jsonb_agg(to_jsonb(a) ORDER BY id) FROM "AdAttacks" a),
      (SELECT jsonb_agg(to_jsonb(r) ORDER BY id) FROM "AdRounds" r),
      (SELECT jsonb_agg(to_jsonb(r) ORDER BY service_id,revision) FROM "AdPatchRevisions" r),
      (SELECT jsonb_agg(to_jsonb(c) ORDER BY service_id) FROM "AdPatchCandidates" c),
      (SELECT jsonb_agg(to_jsonb(c) ORDER BY service_id,part) FROM "AdPatchCandidateChunks" c),
      (SELECT jsonb_agg(to_jsonb(t) ORDER BY service_id,tree_id) FROM "AdPatchSourceTrees" t))"#,
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn maintenance_rotates_two_services_and_patch_lineage_with_durable_retry() {
    let fixture = crate::services::ad::scoring::test_fixture::ad_scoring_fixture().await;
    let pool = &fixture.pool;
    // Capture ownership and its heartbeat need dedicated connections while
    // competing resume jobs hold maintenance/service publication locks.
    let runtime_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(12)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let runtime = Arc::new(Runtime::default());
    let state = crate::services::ad::reset_fixture::runtime_state(&runtime_pool, runtime.clone());
    let (shutdown, rx) = tokio::sync::watch::channel(false);
    let capture = crate::services::traffic::start_capture_reconciler(state.clone(), rx);
    let old = image('a');
    let new = image('b');
    let patched = image('c');
    sqlx::raw_sql(r#"SET LOCAL rsctf.maintenance_writer='on';
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
        UPDATE "GameChallenges" SET ad_self_hosted=false,ad_allow_self_reset=true,build_status=1,
          build_image_digest='registry.example/organizer/service@sha256:'||repeat('a',64)
          WHERE id=900031;
        UPDATE "AdTeamServices" SET container_id='backend-'||id,published_image_backend='backend-'||id
          WHERE challenge_id=900031;"#).execute(pool).await.unwrap();
    sqlx::query(r#"UPDATE "AdTeamServices" SET published_image_ref=$1 WHERE challenge_id=900031"#)
        .bind(&old)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "AdTeamServices" SET published_image_ref=$1 WHERE id=900042"#)
        .bind(&patched)
        .execute(pool)
        .await
        .unwrap();
    let archive = starter();
    let manifest = crate::services::ad::patches::PatchManifest::from_zip(&archive).unwrap();
    let tree = manifest.tree_id();
    sqlx::query(
        r#"INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive)
        VALUES(900031,$1,$2)"#,
    )
    .bind(&tree)
    .bind(&archive)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "AdPatchStarters" SET runtime_image_ref=$1,zip_patch_enabled=true WHERE challenge_id=900031"#)
        .bind(&old).execute(pool).await.unwrap();
    sqlx::query(
        r#"INSERT INTO "AdPatchSourceTrees"(service_id,tree_id,manifest)
        VALUES(900041,$1,$2)"#,
    )
    .bind(&tree)
    .bind(manifest.to_record().unwrap())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchRevisions"(service_id,revision,tree_id,parent_id,commit_id,actor_id,created_at)
        VALUES(900041,3,$1,$1,repeat('e',64),$2,now())"#)
        .bind(&tree).bind(Uuid::new_v4()).execute(pool).await.unwrap();
    let attempt = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "AdPatchBuilds"(service_id,revision,attempt,profile,status)
        VALUES(900041,3,$1,repeat('f',64),'Ready')"#,
    )
    .bind(attempt)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "AdPatchCandidates"(service_id,revision,digest,archive_bytes,
        config_digest,manifest_digest,registry_image_ref)
        VALUES(900041,3,repeat('f',64),1,'sha256:'||repeat('c',64),'sha256:'||repeat('d',64),$1)"#,
    )
    .bind(format!(
        "registry.example/patch/service-900041@sha256:{}",
        "d".repeat(64)
    ))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchCandidateChunks" VALUES(900041,0,'x'::bytea)"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES(900041),(900042)"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdPatchActivationTargets""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        1
    );
    let original_evidence = evidence(pool).await;
    let stale_job = control_jobs::enqueue(pool, ControlJobKind::AdReset, "ad-service:900041",
        fixture.game_id, Some(900031), Uuid::new_v4(), &"1".repeat(64),
        json!({"serviceId":900041,"participationId":900021,"playerPolicy":true,"resetPrepared":true}))
        .await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Value>(r#"SELECT input FROM "ControlPlaneJobs" WHERE id=$1"#)
            .bind(stale_job.id)
            .fetch_one(pool)
            .await
            .unwrap()["patchRuntimeGeneration"],
        0
    );
    // Establish an Editing checkpoint using the production round-boundary path.
    let window = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "CompetitionMaintenanceWindows"(id,game_id,actor_id,state)
        VALUES($1,900001,$2,'Requested')"#,
    )
    .bind(window)
    .bind(Uuid::new_v4())
    .execute(pool)
    .await
    .unwrap();
    assert!(super::enter_if_due(&state, fixture.game_id).await.unwrap());
    sqlx::query(
        r#"UPDATE "GameChallenges" SET container_image=$1,build_image_digest=$1 WHERE id=900031"#,
    )
    .bind(&new)
    .execute(pool)
    .await
    .unwrap();
    control_jobs::enqueue(
        pool,
        ControlJobKind::CompetitionResume,
        "maintenance-fixture",
        fixture.game_id,
        None,
        Uuid::new_v4(),
        &"2".repeat(64),
        json!({"windowId":window}),
    )
    .await
    .unwrap();
    let claimed = control_jobs::claim_next(
        pool,
        ControlJobKind::CompetitionResume,
        Duration::from_secs(60),
    )
    .await
    .unwrap()
    .unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET original_archive_blob_path='changed-source-package' WHERE id=900031"#)
        .execute(pool).await.unwrap();
    assert!(super::execute_resume(&state, &claimed)
        .await
        .unwrap_err()
        .to_string()
        .contains("versioned starter migration"));
    assert_eq!(runtime.destroys.load(Ordering::SeqCst), 0);
    sqlx::query(r#"UPDATE "GameChallenges" SET original_archive_blob_path=NULL WHERE id=900031"#)
        .execute(pool)
        .await
        .unwrap();
    let error = super::execute_resume(&state, &claimed).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("injected second-service teardown failure"),
        "{error}"
    );
    let checkpoint: (String,bool,bool,Option<String>,i64) = sqlx::query_as(r#"
        SELECT w.state,g.ad_scoring_paused,c.is_enabled,s.runtime_image_ref,s.runtime_generation
        FROM "CompetitionMaintenanceWindows" w JOIN "Games" g ON g.id=w.game_id
        JOIN "GameChallenges" c ON c.game_id=g.id JOIN "AdPatchStarters" s ON s.challenge_id=c.id WHERE w.id=$1"#)
        .bind(window).fetch_one(pool).await.unwrap();
    assert_eq!(
        checkpoint,
        ("Applying".into(), true, false, Some(old.clone()), 0)
    );
    assert_eq!(evidence(pool).await, original_evidence);
    // A restart after upgrading an older Applying checkpoint still adds the
    // missing patch plan before it finishes the existing teardown.
    sqlx::query(
        r#"UPDATE "CompetitionMaintenanceWindows"
        SET after_snapshot=jsonb_build_array((after_snapshot->0)-'patchRuntime') WHERE id=$1"#,
    )
    .bind(window)
    .execute(pool)
    .await
    .unwrap();
    // Fail the final transaction after the base update, proving rollback of all pins.
    sqlx::raw_sql(
        r#"CREATE FUNCTION fail_maintenance_audit() RETURNS trigger LANGUAGE plpgsql AS $$
      BEGIN RAISE EXCEPTION 'injected final transaction failure'; END $$;
      CREATE TRIGGER fail_audit BEFORE INSERT ON "AdPatchMaintenanceServiceImages"
        FOR EACH ROW EXECUTE FUNCTION fail_maintenance_audit();"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert!(super::execute_resume(&state, &claimed)
        .await
        .unwrap_err()
        .to_string()
        .contains("injected final transaction failure"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            r#"SELECT runtime_generation FROM "AdPatchStarters" WHERE challenge_id=900031"#
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        0
    );
    sqlx::query(r#"DROP TRIGGER fail_audit ON "AdPatchMaintenanceServiceImages""#)
        .execute(pool)
        .await
        .unwrap();
    let (first, competing) = tokio::join!(
        super::execute_resume(&state, &claimed),
        super::execute_resume(&state, &claimed),
    );
    assert_eq!(first.unwrap()["resumed"], true);
    assert_eq!(competing.unwrap()["resumed"], true);
    assert_eq!(evidence(pool).await, original_evidence);
    let pins: Vec<(Option<String>, Option<String>)> = sqlx::query_as(
        r#"SELECT published_image_ref,previous_image_ref
        FROM "AdTeamServices" ORDER BY id"#,
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        pins,
        vec![(Some(new.clone()), None), (Some(new.clone()), None)]
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            r#"SELECT status FROM "AdPatchBuilds" WHERE service_id=900041"#
        )
        .fetch_one(pool)
        .await
        .unwrap(),
        "Replaced"
    );
    assert!(
        !super::patch_images::job_generation_current(pool, 900031, 0)
            .await
            .unwrap()
    );
    assert!(super::patch_images::job_generation_current(pool, 900031, 1)
        .await
        .unwrap());
    let stale = control_jobs::claim_next(pool, ControlJobKind::AdReset, Duration::from_secs(60))
        .await
        .unwrap()
        .unwrap();
    assert!(crate::services::ad::reset::execute_job(&state, &stale)
        .await
        .unwrap_err()
        .to_string()
        .contains("Maintenance replaced the patch base"));
    // A completed window cannot tear down or reset the generation again.
    let destroys = runtime.destroys.load(Ordering::SeqCst);
    super::execute_resume(&state, &claimed).await.unwrap();
    assert_eq!(runtime.destroys.load(Ordering::SeqCst), destroys);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT runtime_generation FROM "AdPatchStarters""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>(r#"SELECT runtime_image_ref FROM "AdPatchStarters""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        new
    );
    let audit: Vec<Option<String>> = sqlx::query_scalar(
        r#"SELECT published_image_ref FROM "AdPatchMaintenanceServiceImages" ORDER BY service_id"#,
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(audit, vec![Some(old), Some(patched)]);
    // Publishing the new base must not re-introduce the old rollback reference.
    for (service, participant) in [(900041, 900021), (900042, 900022)] {
        let backend = format!("new-{service}");
        sqlx::query(
            r#"UPDATE "AdTeamServices" SET host='fixture',port=8080,container_id=$2,
          published_image_backend=$2,published_image_ref=$3 WHERE id=$1"#,
        )
        .bind(service)
        .bind(&backend)
        .bind(&new)
        .execute(pool)
        .await
        .unwrap();
        let model = crate::models::data::ad_team_service::Model {
            id: service,
            game_id: fixture.game_id,
            participation_id: participant,
            challenge_id: 900031,
            host: String::new(),
            port: 0,
            container_id: None,
            status: crate::utils::enums::AdCheckStatus::Offline as i16,
            last_reset_at: None,
        };
        assert!(
            !crate::services::ad::reset::owns_unpublished_service(pool, &model)
                .await
                .unwrap()
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdPreviousImageTargets""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        0
    );
    control_jobs::enqueue(pool, ControlJobKind::AdReset, "ad-service:900042",
        fixture.game_id, Some(900031), Uuid::new_v4(), &"3".repeat(64),
        json!({"serviceId":900042,"participationId":900022,"playerPolicy":true,"expectedBackendId":"new-900042"}))
        .await.unwrap();
    let reset = control_jobs::claim_next(pool, ControlJobKind::AdReset, Duration::from_secs(60))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reset.input["patchRuntimeGeneration"], 1);
    assert!(crate::services::ad::reset::execute_job(&state, &reset)
        .await
        .unwrap_err()
        .to_string()
        .contains("injected reset preflight failure"));
    assert_eq!(*runtime.pulls.lock().unwrap(), vec![new]);
    // Even a stale writer putting Ready back cannot activate an older generation.
    sqlx::query(r#"UPDATE "AdPatchBuilds" SET status='Ready' WHERE service_id=900041"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdPatchActivationTargets""#)
            .fetch_one(pool)
            .await
            .unwrap(),
        0
    );
    shutdown.send_replace(true);
    capture.await.unwrap();
    runtime_pool.close().await;
    fixture.cleanup().await;
}

#[test]
fn changing_organizer_source_requires_a_versioned_starter_migration() {
    let before = json!({"original_archive_blob_path":"registered-package","build_context_subdir":"src","build_image_digest":"old"});
    let mut after = before.clone();
    after["build_image_digest"] = json!("new");
    assert!(super::patch_images::validate_source(&before, &after).is_ok());
    for (field, value) in [
        ("original_archive_blob_path", "changed-launcher-package"),
        ("build_context_subdir", "other-src"),
    ] {
        let mut changed = after.clone();
        changed[field] = json!(value);
        assert!(super::patch_images::validate_source(&before, &changed)
            .unwrap_err()
            .to_string()
            .contains("versioned starter migration"));
    }
}
