#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::services::control_jobs::{claim_next, ControlJobKind};
use crate::services::worker::AuthorityFixture;

async fn claim(pool: &sqlx::PgPool) -> ClaimedControlJob {
    claim_next(
        pool,
        ControlJobKind::WorkloadRollout,
        Duration::from_secs(900),
    )
    .await
    .unwrap()
    .unwrap()
}

async fn convergence(pool: &sqlx::PgPool, pending: &PendingRollout) -> RolloutConvergence {
    let rows = rollout_states(pool, std::slice::from_ref(pending))
        .await
        .unwrap();
    classify_convergence(pending, rows.get(&pending.container_id))
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn worker_rollout_recovery_fences_publication_and_observation() {
    let fixture = AuthorityFixture::create().await;
    let pool = &fixture.pool;
    for ddl in [
        r#"CREATE TABLE "Games" (id INTEGER PRIMARY KEY);
           CREATE TABLE "GameChallenges" (id INTEGER PRIMARY KEY);
           CREATE TABLE "Participations" (id INTEGER PRIMARY KEY);
           CREATE TABLE "Containers" (id UUID PRIMARY KEY, container_id TEXT, image TEXT, port INTEGER);
           INSERT INTO "Games" VALUES (1);
           INSERT INTO "GameChallenges" VALUES (2);"#,
        crate::migrations::CONTROL_JOBS_SQL,
        crate::migrations::CONTROL_JOB_CANCELLATION_SQL,
        crate::migrations::m0393_error_inbox::UP_SQL,
    ] {
        sqlx::raw_sql(ddl).execute(pool).await.unwrap();
    }
    let session = fixture.insert_current_session().await;
    let store = WorkerStore::new(pool.clone());
    let manager = WorkerContainerManager::new(store.clone());
    let container = Uuid::new_v4();
    let first = WorkerHandle {
        workload_id: Uuid::new_v4(),
        assignment_id: Uuid::new_v4(),
        generation: 1,
    };
    let second = WorkerHandle {
        generation: 2,
        ..first
    };
    let target = rollout_target(true);
    let mut original = target.clone().into_inner();
    original.services[0]
        .environment
        .insert("REVISION".into(), "original".into());
    let original = ValidatedWorkloadSpec::try_from(original).unwrap();
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobs"
        (id, kind, scope_key, game_id, challenge_id, operation_id, fingerprint, input)
        VALUES ($1, 'WorkloadRollout','challenge:2',1,2,$1,$2,'{}')"#,
    )
    .bind(Uuid::new_v4())
    .bind("a".repeat(64))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"UPDATE "WorkerNodes" SET capacity_memory_bytes=536870912"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(
        r#"INSERT INTO "WorkerWorkloads"
          (id, assignment_id, generation, worker_id, spec_hash_sha256, spec)
        VALUES ($1,$2,1,$3,$4,$5)"#,
    )
    .bind(first.workload_id)
    .bind(first.assignment_id)
    .bind(session.worker_id)
    .bind(hex::decode(original.spec_hash().unwrap()).unwrap())
    .bind(serde_json::to_value(original).unwrap())
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "Containers" VALUES ($1, 'other', 'old', 8081)"#)
        .bind(container)
        .execute(pool)
        .await
        .unwrap();
    let update = manager
        .prepare_rollout(first, target.clone())
        .await
        .unwrap()
        .unwrap();
    let old = claim(pool).await;
    // A route lost to teardown must roll back even the new reservation.
    assert_eq!(
        publish_rollout(pool, &old, container, &update, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::Stale
    );
    assert_eq!(
        store
            .get_workload(first.workload_id)
            .await
            .unwrap()
            .unwrap()
            .generation,
        1
    );
    sqlx::query(r#"UPDATE "Containers" SET container_id=$1"#)
        .bind(first.encode())
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "ControlPlaneJobs" SET lease_expires_at_utc=clock_timestamp()-interval '1 second'"#)
        .execute(pool).await.unwrap();
    assert_eq!(
        publish_rollout(pool, &old, container, &update, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::Stale
    );
    let new = claim(pool).await;
    assert_eq!(old.model.id, new.model.id);
    assert_ne!(old.lease_token, new.lease_token);
    assert_eq!(
        publish_rollout(pool, &old, container, &update, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::Stale
    );
    assert_eq!(
        publish_rollout(pool, &new, container, &update, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::Updated { generation: 2 }
    );
    let route = sqlx::query_as::<_, (String, String, i32)>(
        r#"SELECT container_id,image,port FROM "Containers""#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(route, (second.encode(), "next".into(), 8080));

    // Simulate an older release dying between its two commits. Recover the
    // matching definition without increasing generation or changing ownership.
    sqlx::query(r#"UPDATE "Containers" SET container_id=$1"#)
        .bind(first.encode())
        .execute(pool)
        .await
        .unwrap();
    let recover = manager
        .prepare_rollout(first, target)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        publish_rollout(pool, &new, container, &recover, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::AlreadyCurrent { generation: 2 }
    );
    let pending = PendingRollout {
        container_id: container,
        handle: second,
        already_current: true,
    };
    assert_eq!(
        convergence(pool, &pending).await,
        RolloutConvergence::Waiting
    );
    sqlx::raw_sql(
        r#"UPDATE "WorkerWorkloads" SET observed_state='Ready', observed_session_epoch=1;
                     UPDATE "WorkerNodes" SET session_id=gen_random_uuid(), session_epoch=2;"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(
        convergence(pool, &pending).await,
        RolloutConvergence::Waiting
    );
    sqlx::query(r#"UPDATE "WorkerWorkloads" SET observed_session_epoch=2"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(convergence(pool, &pending).await, RolloutConvergence::Ready);
    sqlx::query(r#"UPDATE "Containers" SET container_id=$1"#)
        .bind(first.encode())
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(convergence(pool, &pending).await, RolloutConvergence::Stale);
    sqlx::query(r#"UPDATE "WorkerWorkloads" SET generation=3"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        publish_rollout(pool, &new, container, &recover, "next", 8080)
            .await
            .unwrap(),
        DefinitionUpdateOutcome::Stale
    );
    fixture.destroy().await;
}
