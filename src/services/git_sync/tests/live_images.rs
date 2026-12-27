use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

use super::super::{import_repository_snapshot_manifest, ImportPolicy};
use super::repository_fixture::repository_fixture;
use crate::services::{
    container::{ContainerInfo, ContainerManager, ContainerSpec, ContainerStatus},
    repo_binding_scheduler::RepoScanClaim,
    repository_bindings::live_rollout,
};
use crate::utils::{
    enums::ChallengeBuildStatus,
    error::{AppError, AppResult},
};
use uuid::Uuid;

#[derive(Default)]
struct Runtime {
    unavailable: AtomicBool,
    created: AtomicUsize,
    retired: AtomicUsize,
}

#[async_trait::async_trait]
impl ContainerManager for Runtime {
    async fn create(&self, spec: ContainerSpec) -> AppResult<ContainerInfo> {
        assert_eq!(spec.image, digest('b'));
        assert!(spec.operation_id.unwrap().starts_with("repository:"));
        assert!(spec.proxy_only);
        let rotated = self.created.load(Ordering::SeqCst) > 0;
        assert_eq!(
            spec.flag.as_deref(),
            Some(if rotated { "updated" } else { "fixture" })
        );
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(AppError::unavailable("fixture unavailable"));
        }
        self.created.fetch_add(1, Ordering::SeqCst);
        Ok(ContainerInfo {
            id: if rotated { "rotated" } else { "replacement" }.into(),
            ip: "127.0.0.1".into(),
            port: 9090,
            status: "running".into(),
        })
    }

    async fn is_running(&self, id: &str) -> bool {
        matches!(id, "replacement" | "rotated")
    }

    async fn destroy(&self, id: &str) -> AppResult<()> {
        assert!(matches!(id, "previous" | "replacement"));
        self.retired.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn query(&self, _: &str) -> AppResult<ContainerStatus> {
        Err(AppError::not_found("no metrics"))
    }
}

fn digest(c: char) -> String {
    format!(
        "registry.example.org/team/app@sha256:{}",
        c.to_string().repeat(64)
    )
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_image_rollout_retries_without_losing_the_existing_route_or_extending_the_lease() {
    let mut f = repository_fixture().await;
    let runtime = Arc::new(Runtime::default());
    Arc::get_mut(&mut f.state).unwrap().containers = runtime.clone();
    let policy = f.scan_policy().await;
    let ImportPolicy::BindingScan { owner, attempt, .. } = policy else {
        unreachable!()
    };
    let claim = RepoScanClaim {
        id: f.binding.id,
        repo_url: f.binding.repo_url.clone(),
        owner,
        attempt,
        manual: false,
        claimed_at: f.now,
    };
    let st = &f.state;
    let game = f.game.id;
    let source = format!("binding/{}/event/web/challenge.yaml", claim.id);
    let dir = f.root.join("web");
    tokio::fs::create_dir_all(&dir).await.unwrap();
    let path = dir.join("challenge.yaml");
    let write = |image: &str| {
        std::fs::write(&path,format!(
        "name: Service\ntype: StaticContainer\nflags: [fixture]\ncontainer:\n  enableSharedContainer: true\n  exposePort: 8080\n  containerImage: '{image}'\n"
    )).unwrap()
    };
    let import = || import_repository_snapshot_manifest(st, game, &path, policy, claim.id, &source);
    write(&digest('a'));
    let id = import().await.unwrap().challenge_id;
    let uid = Uuid::new_v4();
    let deadline = f.now + chrono::Duration::minutes(10);
    sqlx::query(r#"INSERT INTO "Containers" (id,image,container_id,status,started_at,expect_stop_at,is_proxy,ip,port)
           VALUES ($1,'previous-identity','previous',$2,now(),$3,true,'127.0.0.1',8080)"#)
        .bind(uid).bind(crate::utils::enums::ContainerStatus::Running as i16).bind(deadline)
        .execute(st.pg()).await.unwrap();
    sqlx::query(
        r#"UPDATE "GameChallenges" SET shared_container_id=$2, is_enabled=true,
        build_status=1,build_image_digest=$3 WHERE id=$1"#,
    )
    .bind(id)
    .bind(uid)
    .bind(digest('a'))
    .execute(st.pg())
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour' WHERE id=$1"#)
        .bind(game)
        .execute(st.pg())
        .await
        .unwrap();
    let route = || {
        sqlx::query_as::<_,(String,String,i32,bool)>(
        r#"SELECT d.build_image_digest,c.container_id,c.port,c.expect_stop_at=$2
           FROM "GameChallenges" d JOIN "Containers" c ON c.id=d.shared_container_id WHERE c.id=$1"#)
        .bind(uid).bind(deadline).fetch_one(st.pg())
    };
    assert!(crate::services::repository_bindings::has_live_demand(
        &mut *st.pg().acquire().await.unwrap(),
        id
    )
    .await
    .unwrap());
    write("");
    assert!(import().await.is_err());
    assert_eq!(
        route().await.unwrap(),
        (digest('a'), "previous".into(), 8080, true)
    );
    write(&digest('b'));
    let changed = import().await.unwrap();
    assert!(!changed.build_queued && !changed.runtime_update_deferred);
    let ids = [id];
    let rollout = || live_rollout::reconcile(st, &claim, game, &ids);
    runtime.unavailable.store(true, Ordering::SeqCst);
    assert!(rollout().await.is_err());
    assert_eq!(
        route().await.unwrap(),
        (digest('b'), "previous".into(), 8080, true)
    );
    assert_eq!(runtime.retired.load(Ordering::SeqCst), 0);
    runtime.unavailable.store(false, Ordering::SeqCst);
    assert!(!import().await.unwrap().build_queued);
    assert_eq!(rollout().await.unwrap(), 1);
    assert_eq!(
        route().await.unwrap(),
        (digest('b'), "replacement".into(), 9090, true)
    );
    assert_eq!(rollout().await.unwrap(), 0);
    assert_eq!(runtime.created.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.retired.load(Ordering::SeqCst), 1);
    // Updating score alone keeps the same backend. A flag-only rotation must
    // survive a retry even though the old and new runtime digests are equal.
    let manifest = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{manifest}originalScore: 750\n")).unwrap();
    assert!(!import().await.unwrap().build_queued);
    assert_eq!(rollout().await.unwrap(), 0);
    std::fs::write(&path, manifest.replace("[fixture]", "[updated]")).unwrap();
    assert!(!import().await.unwrap().build_queued);
    runtime.unavailable.store(true, Ordering::SeqCst);
    assert!(rollout().await.is_err());
    assert_eq!(
        route().await.unwrap(),
        (digest('b'), "replacement".into(), 9090, true)
    );
    runtime.unavailable.store(false, Ordering::SeqCst);
    assert!(!import().await.unwrap().build_queued);
    assert_eq!(rollout().await.unwrap(), 1);
    assert_eq!(
        route().await.unwrap(),
        (digest('b'), "rotated".into(), 9090, true)
    );
    assert_eq!(rollout().await.unwrap(), 0);
    assert_eq!(runtime.created.load(Ordering::SeqCst), 2);
    assert_eq!(runtime.retired.load(Ordering::SeqCst), 2);
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn idle_archive_change_stays_on_demand_and_a_text_edit_reuses_the_image() {
    let f = repository_fixture().await;
    let policy = f.scan_policy().await;
    let st = &f.state;
    let source = format!("binding/{}/event/web/challenge.yaml", f.binding.id);
    let dir = f.root.join("web");
    tokio::fs::create_dir_all(dir.join("src")).await.unwrap();
    let manifest = dir.join("challenge.yaml");
    let dockerfile = dir.join("src/Dockerfile");
    tokio::fs::write(&dockerfile, "FROM scratch\n")
        .await
        .unwrap();
    tokio::fs::write(
        &manifest,
        "name: Test\ntype: StaticContainer\nflags: [fixture]\ncontainer:\n  exposePort: 80\n",
    )
    .await
    .unwrap();
    let import = || {
        import_repository_snapshot_manifest(st, f.game.id, &manifest, policy, f.binding.id, &source)
    };
    let id = import().await.unwrap().challenge_id;
    sqlx::query(r#"INSERT INTO "Configs"(config_key,value) VALUES('ContainerPolicy:BuildImagesOnDemand','true')
        ON CONFLICT(config_key) DO UPDATE SET value='true'"#).execute(st.pg()).await.unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=true,build_status=1,build_image_digest=$2 WHERE id=$1"#)
        .bind(id).bind(format!("sha256:{}","a".repeat(64))).execute(st.pg()).await.unwrap();
    let state = || {
        sqlx::query_as::<_,(String,i16,Option<String>)>(
        r#"SELECT original_archive_blob_path,build_status,build_image_digest FROM "GameChallenges" WHERE id=$1"#)
        .bind(id).fetch_one(st.pg())
    };
    let old = state().await.unwrap();
    assert!(!crate::services::repository_bindings::has_live_demand(
        &mut *st.pg().acquire().await.unwrap(),
        id
    )
    .await
    .unwrap());
    tokio::fs::write(&manifest,"name: Renamed\ntype: StaticContainer\nflags: [fixture]\ndescription: New text\ncontainer:\n  exposePort: 80\n").await.unwrap();
    assert!(!import().await.unwrap().build_queued);
    assert_eq!(state().await.unwrap(), old);
    tokio::fs::write(&dockerfile, "FROM scratch\nLABEL revision=2\n")
        .await
        .unwrap();
    assert!(import().await.unwrap().build_queued);
    let fresh = state().await.unwrap();
    assert_ne!(fresh.0, old.0);
    assert_eq!(fresh.1, ChallengeBuildStatus::Queued as i16);
    assert!(fresh.2.is_none());
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn scanner_only_resumes_its_own_competition_window() {
    use crate::services::ad::maintenance::{
        current,
        repository::{finish, request},
    };

    let f = repository_fixture().await;
    let policy = f.scan_policy().await;
    let ImportPolicy::BindingScan { owner, attempt, .. } = policy else {
        unreachable!()
    };
    let claim = RepoScanClaim {
        id: f.binding.id,
        repo_url: f.binding.repo_url.clone(),
        owner,
        attempt,
        manual: false,
        claimed_at: f.now,
    };
    let st = &f.state;
    let id = f.game.id;
    sqlx::query(
        r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour',
          ad_scoring_start_round=1,koth_scoring_start_round=1 WHERE id=$1"#,
    )
    .bind(id)
    .execute(st.pg())
    .await
    .unwrap();
    let paused = || {
        sqlx::query_scalar::<_, bool>(r#"SELECT ad_scoring_paused FROM "Games" WHERE id=$1"#)
            .bind(id)
            .fetch_one(st.pg())
    };

    request(st, id, policy).await.unwrap();
    let window = current(st.pg(), id).await.unwrap().unwrap();
    assert_eq!(window.state, "Editing");
    assert_eq!(window.effective_from_round, Some(1));
    assert!(paused().await.unwrap());
    request(st, id, policy).await.unwrap();
    assert_eq!(current(st.pg(), id).await.unwrap().unwrap().id, window.id);
    finish(st, &claim, false).await.unwrap();
    assert!(!paused().await.unwrap());
    assert_eq!(
        current(st.pg(), id).await.unwrap().unwrap().state,
        "Completed"
    );

    sqlx::query(
        r#"INSERT INTO "CompetitionMaintenanceWindows"(game_id,id,actor_id,state)
                   VALUES($1,$2,$3,'Requested')"#,
    )
    .bind(id)
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .execute(st.pg())
    .await
    .unwrap();
    assert!(crate::services::ad::maintenance::enter_if_due(st, id)
        .await
        .unwrap());
    assert!(request(st, id, policy).await.is_err());
    finish(st, &claim, false).await.unwrap();
    assert!(paused().await.unwrap());
    assert_eq!(
        current(st.pg(), id).await.unwrap().unwrap().state,
        "Editing"
    );
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}
