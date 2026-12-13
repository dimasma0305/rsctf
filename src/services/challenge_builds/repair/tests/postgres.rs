use super::*;
use crate::migrations::{m0394_challenge_image_repairs, Migrator, MigratorTrait};
use crate::services::challenge_mutations::load_challenge_locked;
use crate::services::image_storage::COMMIT_REMOVED_IDENTITY_SQL;
use crate::utils::enums::ChallengeType;
use crate::utils::test_database::TestDatabase;
use sea_orm::SqlxPostgresConnector;
use sqlx::PgPool;

const TAG: &str = "rsctf/test/repair:latest";
const REASON: &str = "Docker daemon unavailable.";

async fn fixture() -> (TestDatabase, game_challenge::Model) {
    let db = TestDatabase::new("image_repair_queue").await;
    let conn = SqlxPostgresConnector::from_sqlx_postgres_pool(db.pool.clone());
    Migrator::up(&conn, None).await.unwrap();
    // Exercise the migration a second time, including its trigger definition.
    sqlx::raw_sql(m0394_challenge_image_repairs::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    let (public, private) = crate::utils::crypto_utils::generate_game_keypair();
    let game_id: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Games"
               (title, public_key, private_key, hidden, practice_mode, summary, content,
                accept_without_review, allow_user_submissions, writeup_required,
                team_member_count_limit, container_count_limit, start_time_utc, end_time_utc,
                writeup_deadline, writeup_note, blood_bonus_value, ad_allow_snapshot_download,
                ad_scoring_paused)
           VALUES ('Repair test', $1, $2, TRUE, FALSE, '', '', TRUE, FALSE, FALSE, 0, 0,
                   now() - interval '1 hour', now() + interval '1 hour',
                   now() + interval '2 hours', '', 0, TRUE, FALSE)
           RETURNING id"#,
    )
    .bind(public)
    .bind(private)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let challenge = add_challenge(&db.pool, game_id, ChallengeType::StaticContainer, TAG).await;
    (db, challenge)
}

async fn add_challenge(
    pool: &PgPool,
    game_id: i32,
    kind: ChallengeType,
    tag: &str,
) -> game_challenge::Model {
    let id: i32 = sqlx::query_scalar(
        r#"INSERT INTO "GameChallenges"
               (game_id, title, content, category, "Type", is_enabled, submission_limit,
                accepted_count, submission_count, review_status, build_status, last_build_log,
                enable_traffic_capture, enable_shared_container, original_score, min_score_rate,
                difficulty, score_curve, ad_allow_egress, ad_allow_self_reset, ad_ssh_requires_flag,
                ad_self_hosted, container_image, build_image_digest, original_archive_blob_path,
                build_context_subdir, expose_port, memory_limit, cpu_count, storage_limit)
           VALUES ($1, $3::text, '', 0, $2, TRUE, 0, 0, 0, 0, 1, 'Published',
                   FALSE, FALSE, 500, 0.25, 5, 0, FALSE, FALSE, FALSE, FALSE,
                   $3, $4, $5, '.', 8080, 64, 1, 32)
           RETURNING id"#,
    )
    .bind(game_id)
    .bind(kind as i16)
    .bind(tag)
    .bind(format!("sha256:{}", "a".repeat(64)))
    .bind("c".repeat(64))
    .fetch_one(pool)
    .await
    .unwrap();
    let mut connection = pool.acquire().await.unwrap();
    load_challenge_locked(&mut connection, game_id, id)
        .await
        .unwrap()
}

async fn fail_repair(
    pool: &PgPool,
    challenge: &game_challenge::Model,
) -> AppResult<Option<build_record::Model>> {
    let mut connection = pool.acquire().await?;
    record_repair_failure(
        &mut connection,
        challenge,
        challenge.build_image_digest.as_deref().unwrap(),
        1,
        Utc::now(),
        REASON,
    )
    .await
}

async fn assert_exclusive_claim(pool: &PgPool, id: i32) {
    let (left, right) = tokio::join!(queue::claim(pool), queue::claim(pool));
    let ids = [left.unwrap(), right.unwrap()]
        .into_iter()
        .flatten()
        .map(|claim| claim.challenge_id)
        .collect::<Vec<_>>();
    assert_eq!(ids, [id]);
    assert!(queue::claim(pool).await.unwrap().is_none());
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn on_demand_skips_old_practice_repairs_without_starving_eager_work() {
    use ChallengeType::{AttackDefense, DynamicContainer, KingOfTheHill, StaticContainer};

    let (db, challenge) = fixture().await;
    let pool = &db.pool;
    let game = challenge.game_id;
    sqlx::query(
        r#"UPDATE "Games" SET practice_mode = TRUE, start_time_utc = now() - interval '60 days',
                  end_time_utc = now() - interval '30 days' WHERE id = $1"#,
    )
    .bind(game)
    .execute(pool)
    .await
    .unwrap();
    let dynamic = add_challenge(pool, game, DynamicContainer, "docker.io/rsctf/test/dynamic").await;
    let custom = add_challenge(pool, game, StaticContainer, "other/test:latest").await;
    let service = add_challenge(pool, game, AttackDefense, "rsctf/test/service").await;
    let hill = add_challenge(pool, game, KingOfTheHill, "rsctf/test/hill").await;

    // Simulate an upgrade with both a failed repair and unstarted jobs.
    fail_repair(pool, &challenge).await.unwrap().unwrap();
    let due: DateTime<Utc> = sqlx::query_scalar(
        r#"UPDATE "ChallengeImageRepairs" SET next_retry_at = now() - interval '1 minute'
            WHERE challenge_id = $1 RETURNING next_retry_at"#,
    )
    .bind(challenge.id)
    .fetch_one(pool)
    .await
    .unwrap();
    for row in queue::page(pool, 0).await.unwrap() {
        assert!(queue::enqueue(pool, &row).await.unwrap());
    }
    set_on_demand(pool, true).await;
    for lazy in [&challenge, &dynamic] {
        assert!(image_storage::defer_background_build(pool, lazy)
            .await
            .unwrap());
    }
    for eager in [&custom, &service, &hill] {
        assert!(!image_storage::defer_background_build(pool, eager)
            .await
            .unwrap());
        let job = queue::claim(pool).await.unwrap().unwrap();
        assert_eq!(job.challenge_id, eager.id);
    }
    assert!(queue::claim(pool).await.unwrap().is_none());
    let unchanged: bool = sqlx::query_scalar(
        r#"SELECT attempts = 1 AND next_retry_at = $2 AND last_error = $3
                  AND claimed_until IS NULL AND source_digest = $4
             FROM "ChallengeImageRepairs" WHERE challenge_id = $1"#,
    )
    .bind(challenge.id)
    .bind(due)
    .bind(REASON)
    .bind(&challenge.build_image_digest)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(unchanged);

    set_on_demand(pool, false).await;
    for id in [challenge.id, dynamic.id] {
        assert_eq!(queue::claim(pool).await.unwrap().unwrap().challenge_id, id);
    }
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn repair_queue_serializes_claims_and_records_failure_atomically() {
    let (db, challenge) = fixture().await;
    let pool = &db.pool;
    let rows = queue::page(pool, 0).await.unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.id, challenge.id);
    assert!(queue::page(pool, row.id).await.unwrap().is_empty());
    let (left, right) = tokio::join!(queue::enqueue(pool, row), queue::enqueue(pool, row));
    assert_ne!(left.unwrap(), right.unwrap());
    assert!(queue::page(pool, 0).await.unwrap().is_empty());
    assert_exclusive_claim(pool, row.id).await;

    // Crash recovery must not require another catalog scan.
    sqlx::query(
        r#"UPDATE "ChallengeImageRepairs" SET claimed_until = now() - interval '1 second'
            WHERE challenge_id = $1"#,
    )
    .bind(row.id)
    .execute(pool)
    .await
    .unwrap();
    assert_exclusive_claim(pool, row.id).await;

    // Fail the second write. Neither the lease nor the attempt count may change.
    sqlx::query(
        r#"ALTER TABLE "BuildRecords" ADD CONSTRAINT reject_repair
           CHECK (trigger <> 'RuntimeRepair')"#,
    )
    .execute(pool)
    .await
    .unwrap();
    assert!(fail_repair(pool, &challenge).await.is_err());
    let unchanged: bool = sqlx::query_scalar(
        r#"SELECT attempts = 0 AND last_error IS NULL AND claimed_until > now()
             FROM "ChallengeImageRepairs" WHERE challenge_id = $1"#,
    )
    .bind(row.id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(unchanged);
    sqlx::query(r#"ALTER TABLE "BuildRecords" DROP CONSTRAINT reject_repair"#)
        .execute(pool)
        .await
        .unwrap();
    let audit = fail_repair(pool, &challenge).await.unwrap().unwrap();
    let recorded: bool = sqlx::query_scalar(
        r#"SELECT r.attempts = 1 AND r.claimed_until IS NULL
                  AND r.next_retry_at > now() AND r.next_retry_at <= now() + interval '30 seconds'
                  AND r.source_digest = $2 AND r.last_error = $3
                  AND c.build_status = 1 AND c.build_image_digest = $2 AND c.last_build_log = 'Published'
                  AND b.trigger = 'RuntimeRepair' AND b.attempt = r.attempts AND b.status = 2
                  AND b.log_tail = r.last_error AND b.digest IS NULL
             FROM "ChallengeImageRepairs" r JOIN "GameChallenges" c ON c.id = r.challenge_id
             JOIN "BuildRecords" b ON b.challenge_id = c.id
            WHERE c.id = $1 AND b.id = $4"#,
    )
    .bind(row.id)
    .bind(&row.digest)
    .bind(REASON)
    .bind(audit.id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(recorded);
    assert!(queue::claim(pool).await.unwrap().is_none());
    assert!(!queue::enqueue(pool, row).await.unwrap());
    sqlx::query(
        r#"UPDATE "ChallengeImageRepairs" SET next_retry_at = now() - interval '1 second'
            WHERE challenge_id = $1"#,
    )
    .bind(row.id)
    .execute(pool)
    .await
    .unwrap();
    assert_exclusive_claim(pool, row.id).await;

    // The organizer publishes while a claimed attempt still has the old definition.
    let replacement = format!("sha256:{}", "b".repeat(64));
    sqlx::query(r#"UPDATE "GameChallenges" SET build_image_digest = $2 WHERE id = $1"#)
        .bind(row.id)
        .bind(&replacement)
        .execute(pool)
        .await
        .unwrap();
    assert!(!queue::enqueue(pool, row).await.unwrap());
    assert!(fail_repair(pool, &challenge).await.unwrap().is_none());
    let stale = sqlx::query(PUBLISH_BUILD_OUTCOME_SQL)
        .bind(row.id)
        .bind(ChallengeBuildStatus::Success as i16)
        .bind("stale")
        .bind(&row.digest)
        .bind(&challenge.container_image)
        .bind(&challenge.original_archive_blob_path)
        .bind(&challenge.build_context_subdir)
        .bind(&row.digest)
        .bind(&challenge.runtime_profile)
        .bind(challenge.challenge_type as i16)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(stale.rows_affected(), 0);
    let fresh = queue::page(pool, 0).await.unwrap();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].digest, replacement);
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn idle_eviction_suppresses_scans_but_not_demand_or_changed_sources() {
    let (db, challenge) = fixture().await;
    let pool = &db.pool;
    let rows = queue::page(pool, 0).await.unwrap();
    let row = &rows[0];
    let scope = Uuid::new_v4().simple().to_string();
    let reference = canonical_managed_image_tag(TAG).unwrap();
    let token = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO "BuildImageOwnerships"
               (installation_scope, canonical_ref, image_id, cleanup_claim_token,
                cleanup_claim_until, cleanup_removal_started)
           VALUES ($1, $2, $3, $4, now() + interval '1 minute', TRUE)"#,
    )
    .bind(&scope)
    .bind(&reference)
    .bind(&row.digest)
    .bind(token)
    .execute(pool)
    .await
    .unwrap();
    let evict = |claim: Uuid| {
        sqlx::query_scalar::<_, bool>(COMMIT_REMOVED_IDENTITY_SQL)
            .bind(&scope)
            .bind(&reference)
            .bind(&row.digest)
            .bind(claim)
            .bind(vec![row.id])
            .fetch_one(pool)
    };
    assert!(!evict(Uuid::new_v4()).await.unwrap());
    assert!(queue::enqueue(pool, row).await.unwrap());
    assert_exclusive_claim(pool, row.id).await;
    assert!(evict(token).await.unwrap());
    let idle: bool = sqlx::query_scalar(
        r#"SELECT attempts = 0 AND next_retry_at IS NULL AND claimed_until IS NULL
             FROM "ChallengeImageRepairs" WHERE challenge_id = $1 AND source_digest = $2"#,
    )
    .bind(row.id)
    .bind(&row.digest)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(idle);
    assert!(queue::page(pool, 0).await.unwrap().is_empty());
    assert!(!queue::enqueue(pool, row).await.unwrap());
    assert!(queue::claim(pool).await.unwrap().is_none());

    // Demand can replace an idle marker with bounded retry state. A source
    // change invalidates that state even if the published digest is the same.
    assert!(fail_repair(pool, &challenge).await.unwrap().is_some());
    sqlx::query(r#"UPDATE "GameChallenges" SET original_archive_blob_path = $2 WHERE id = $1"#)
        .bind(row.id)
        .bind("d".repeat(64))
        .execute(pool)
        .await
        .unwrap();
    assert!(fail_repair(pool, &challenge).await.unwrap().is_none());
    assert!(!queue::enqueue(pool, row).await.unwrap());
    assert_eq!(queue::page(pool, 0).await.unwrap().len(), 1);
    db.close().await;
}
