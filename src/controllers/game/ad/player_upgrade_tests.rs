//! The pre-finals schema uses one timestamp for ZIP deployment and starter reset.
use super::{activation, cycle};
use crate::migrations::{
    ensure_exclusive_cutover_ready, ensure_schema_current, Migrator, MigratorTrait,
};
use crate::services::ad::scoring::test_fixture::{ad_scoring_fixture_with_steps, AdScoringFixture};
use sea_orm::SqlxPostgresConnector;
use sqlx::PgPool;
use uuid::Uuid;

async fn seed_legacy_service(pool: &PgPool) -> Uuid {
    // m0001 derives columns from today's entities, whereas a real 0405
    // installation has neither of the new challenge columns.
    sqlx::query(
        r#"ALTER TABLE "GameChallenges" DROP COLUMN IF EXISTS ad_allow_own_flag_for_ssh_unlock"#,
    )
    .execute(pool)
    .await
    .unwrap();
    let starter = format!("sha256:{}", "a".repeat(64));
    let current = format!("sha256:{}", "b".repeat(64));
    let captain = cycle::register_service(pool, &starter, &current, 8080).await;
    // Publish twice through the actual history trigger to retain a rollback target.
    for (backend, image) in [("e".repeat(64), starter), ("f".repeat(64), current)] {
        sqlx::query(
            r#"UPDATE "AdTeamServices" SET container_id=$1, published_image_backend=$1,
                    published_image_ref=$2, port=8080, last_reset_at=clock_timestamp()
                WHERE id=900041"#,
        )
        .bind(backend)
        .bind(image)
        .execute(pool)
        .await
        .unwrap();
    }
    sqlx::raw_sql(r#"
        INSERT INTO "AdPatchUnlocks" VALUES (900041) ON CONFLICT DO NOTHING;
        INSERT INTO "TrafficCaptureFiles"(challenge_id,participation_id,file_name,size_bytes,modified_at_utc)
            VALUES (900031,900021,'fixture.pcap',128,clock_timestamp());
        INSERT INTO "PlayerContainerOperations"(operation_id,scope_key,actor_user_id,game_id,
            challenge_id,intent,publication_id,state,result,lease_expires_at_utc)
            VALUES (gen_random_uuid(),'fixture:shared','00000000-0000-0000-0000-000000000011',
                    900001,900031,'Create',gen_random_uuid(),'Succeeded','{}',clock_timestamp());
    "#).execute(pool).await.unwrap();
    let config = format!("sha256:{}", "c".repeat(64));
    let image = format!(
        "registry.invalid/finals/service-900041@sha256:{}",
        "d".repeat(64)
    );
    activation::ready_candidate(pool, captain, &config, &image).await
}

// Compare complete fixture rows, excluding only the columns added by the upgrade.
// Never print the snapshots, even when the assertion fails.
async fn snapshot(pool: &PgPool) -> serde_json::Value {
    sqlx::query_scalar(r#"
        SELECT jsonb_build_object(
            'game', (SELECT to_jsonb(g)-'ad_sla_revision' FROM "Games" g WHERE id=900001),
            'challenge', (SELECT to_jsonb(c)-'ad_allow_own_flag_for_ssh_unlock'-'ad_ssh_own_flag_since'
                            FROM "GameChallenges" c WHERE id=900031),
            'services', (SELECT jsonb_agg(to_jsonb(s)-'last_replaced_at'-'deploy_available_at' ORDER BY id)
                            FROM "AdTeamServices" s),
            'starter', (SELECT to_jsonb(s) FROM "AdPatchStarters" s WHERE challenge_id=900031),
            'unlock', (SELECT to_jsonb(u) FROM "AdPatchUnlocks" u WHERE service_id=900041),
            'source', (SELECT to_jsonb(t) FROM "AdPatchSourceTrees" t WHERE service_id=900041),
            'revision', (SELECT to_jsonb(r) FROM "AdPatchRevisions" r WHERE service_id=900041),
            'build', (SELECT to_jsonb(b) FROM "AdPatchBuilds" b WHERE service_id=900041),
            'candidate', (SELECT to_jsonb(c) FROM "AdPatchCandidates" c WHERE service_id=900041),
            'rounds', (SELECT jsonb_agg(r ORDER BY id) FROM "AdRounds" r),
            'flags', (SELECT jsonb_agg(f ORDER BY id) FROM "AdFlags" f),
            'checks', (SELECT jsonb_agg(c ORDER BY id) FROM "AdCheckResults" c),
            'deliveries', (SELECT jsonb_agg(d ORDER BY round_id, team_service_id) FROM "AdFlagDeliveryResults" d),
            'attacks', (SELECT jsonb_agg(a ORDER BY flag_id) FROM "AdAttacks" a),
            'capture', (SELECT to_jsonb(f)-'closed_id'-'publish_after_utc'-'local_file_id'
                           FROM "TrafficCaptureFiles" f WHERE file_name='fixture.pcap'),
            'receipt', (SELECT to_jsonb(o)-'shared_verified_at_utc' FROM "PlayerContainerOperations" o
                           WHERE scope_key='fixture:shared'))
    "#).fetch_one(pool).await.unwrap()
}

async fn eligibility(pool: &PgPool, attempt: Uuid) -> (bool, bool) {
    sqlx::query_as(
        r#"SELECT
        EXISTS(SELECT 1 FROM "AdPatchActivationTargets"
               WHERE service_id=900041 AND revision=1 AND attempt=$1),
        EXISTS(SELECT 1 FROM "AdPreviousImageTargets" WHERE service_id=900041)"#,
    )
    .bind(attempt)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn assert_safe_defaults(pool: &PgPool) {
    let safe: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (SELECT 1 FROM "GameChallenges" WHERE id=900031
            AND NOT ad_allow_own_flag_for_ssh_unlock AND ad_ssh_own_flag_since IS NULL)
        AND NOT EXISTS (SELECT 1 FROM "AdSshOwnFlagProofs")
        AND EXISTS (SELECT 1 FROM "AdTeamServices" WHERE id=900041 AND last_reset_at IS NOT NULL
            AND last_replaced_at IS NULL AND deploy_available_at IS NULL)
        AND to_regclass('ix_ad_service_job_timeline') IS NOT NULL
        AND EXISTS (SELECT 1 FROM "Games" WHERE id=900001 AND ad_sla_revision=0)
        AND NOT EXISTS (SELECT 1 FROM "AdSlaDecisions")
        AND EXISTS (SELECT 1 FROM "PlayerContainerOperations" WHERE scope_key='fixture:shared'
            AND shared_verified_at_utc IS NULL)
        AND NOT EXISTS (SELECT 1 FROM "TeamRemovalLeases")
        AND (SELECT count(*) FROM "SessionAuthorizationGenerations")=512
        AND EXISTS (SELECT 1 FROM "TrafficCaptureFiles" WHERE file_name='fixture.pcap'
            AND closed_id IS NULL AND publish_after_utc IS NULL AND local_file_id IS NULL)
    "#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(
        safe,
        "legacy records acquired unintended policy, leases or publication state"
    );
}

async fn legacy_fixture() -> AdScoringFixture {
    let baseline = Migrator::migrations()
        .iter()
        .position(|m| m.name() == "m0405_ad_zip_sharing")
        .unwrap()
        + 1;
    ad_scoring_fixture_with_steps(Some(baseline.try_into().unwrap())).await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finals_upgrade_drains_legacy_writers_and_preserves_live_service_history() {
    let fixture = legacy_fixture().await;
    let pool = &fixture.pool;
    let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
    let attempt = seed_legacy_service(pool).await;
    let before = snapshot(pool).await;
    assert_eq!(eligibility(pool, attempt).await, (false, true));
    assert!(ensure_schema_current(&db).await.is_err());

    // Isolate 0407's guard from earlier exclusive migrations. Check the same
    // non-forced admission path used by an all-in-one process on restart.
    Migrator::up(&db, Some(1)).await.unwrap();
    let mut old = pool.begin().await.unwrap();
    sqlx::query("SET LOCAL application_name = 'legacy-rsctf-engine'")
        .execute(&mut *old)
        .await
        .unwrap();
    let blocked = ensure_exclusive_cutover_ready(&db, false)
        .await
        .unwrap_err();
    assert!(blocked.to_string().contains("other PostgreSQL client"));
    old.rollback().await.unwrap();
    assert!(before == snapshot(pool).await);
    assert_eq!(eligibility(pool, attempt).await, (false, true));

    ensure_exclusive_cutover_ready(&db, false).await.unwrap();
    Migrator::up(&db, None).await.unwrap();
    ensure_schema_current(&db).await.unwrap();
    assert_safe_defaults(pool).await;
    assert!(
        before == snapshot(pool).await,
        "upgrade changed existing event data"
    );
    // A previous reset no longer consumes the deployment timer. Rollback
    // stays available without having to publish or rebuild either image.
    assert_eq!(eligibility(pool, attempt).await, (true, true));
    drop(db);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finals_upgrade_carries_only_the_remaining_zip_wait_and_keeps_rollback_open() {
    let fixture = legacy_fixture().await;
    let pool = &fixture.pool;
    let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
    let attempt = seed_legacy_service(pool).await;
    sqlx::query(
        r#"INSERT INTO "AdDeployedPatchImages"(service_id,image_ref,revision,finished_at)
        SELECT id,published_image_ref,1,statement_timestamp()-interval '2 seconds'
          FROM "AdTeamServices" WHERE id=900041"#,
    )
    .execute(pool)
    .await
    .unwrap();
    Migrator::up(&db, None).await.unwrap();
    assert_eq!(eligibility(pool, attempt).await, (false, true));
    let carried: bool = sqlx::query_scalar(
        r#"SELECT s.deploy_available_at=d.finished_at+interval '30 seconds'
         FROM "AdTeamServices" s JOIN "AdDeployedPatchImages" d ON d.service_id=s.id
         WHERE s.id=900041"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(carried);

    // Simulate the exact boundary without sleeping. Replaying the migration
    // must not replace an existing deadline with one derived from history.
    sqlx::query(
        r#"UPDATE "AdTeamServices" SET deploy_available_at=clock_timestamp() WHERE id=900041"#,
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::raw_sql(crate::migrations::m0407_ad_service_cooldowns::UP_SQL)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(eligibility(pool, attempt).await, (true, true));
    drop(db);
    fixture.cleanup().await;
}
