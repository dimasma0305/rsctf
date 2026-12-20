use super::{checkpoint_reset_replacement, prepare_service_reset};
use crate::services::ad::scoring::test_fixture::ad_scoring_fixture;
use sea_orm::SqlxPostgresConnector;
use serde_json::{json, Value};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn interrupted_capture_parks_one_job_and_voids_only_its_undelivered_tick() {
    use crate::services::ad::reset::recovery;
    use crate::services::control_jobs::{self, ControlJobKind};
    use std::time::Duration;

    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let job = Uuid::new_v4();
    sqlx::raw_sql(
        r#"
        UPDATE "GameChallenges" SET ad_self_hosted=FALSE WHERE id=900031;
        UPDATE "AdTeamServices" SET container_id='old',host='',port=0 WHERE id=900041;
        DELETE FROM "AdFlagDeliveryResults" WHERE round_id=900108;
        INSERT INTO "TrafficCaptureReconcileRequests" (generation,container_id,action,requested_at)
        VALUES (11,'old','Stop',now());
    "#,
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobs"
        (id,kind,scope_key,game_id,challenge_id,operation_id,fingerprint,status,input)
        VALUES ($1,'AdRollback','ad-service:900041',900001,900031,$1,'fixture',0,$2)"#,
    )
    .bind(job)
    .bind(json!({"serviceId":900041,"participationId":900021,
            "resetPrepared":true,"retiredBackendId":"old","playerPolicy":true}))
    .execute(pool)
    .await
    .unwrap();
    let claim =
        || control_jobs::claim_next(pool, ControlJobKind::AdRollback, Duration::from_secs(60));
    let claimed = claim().await.unwrap().unwrap();
    recovery::require_current_claim(pool, &claimed)
        .await
        .unwrap();
    fixture.seed_capture_owner(false, 60).await;
    let mut connection = pool.acquire().await.unwrap();
    recovery::void_interrupted_resets(&mut connection, 900001, 900108)
        .await
        .unwrap();
    let count = || {
        sqlx::query_scalar::<_, i64>(
            r#"SELECT count(*) FROM "AdFlagDeliveryResults" WHERE round_id=900108"#,
        )
        .fetch_one(pool)
    };
    assert_eq!(count().await.unwrap(), 0);
    assert!(recovery::defer(pool, &claimed, "other", 11).await.is_err());
    recovery::defer(pool, &claimed, "old", 11).await.unwrap();
    assert!(recovery::require_current_claim(pool, &claimed)
        .await
        .is_err());
    assert!(!control_jobs::complete(
        pool,
        job,
        claimed.lease_token,
        claimed.input_revision,
        json!({})
    )
    .await
    .unwrap());
    assert!(claim().await.unwrap().is_none());
    assert!(control_jobs::request_cancellation(pool, job).await.is_err());
    // Even a confirmed timeout cannot erase a completed checker verdict.
    recovery::void_interrupted_resets(&mut connection, 900001, 900108)
        .await
        .unwrap();
    assert_eq!(count().await.unwrap(), 0);
    sqlx::query(
        r#"UPDATE "AdCheckResults" SET sla_credit=NULL,flag_verified=FALSE
                    WHERE round_id=900108 AND team_service_id=900041"#,
    )
    .execute(pool)
    .await
    .unwrap();
    for round in [900107, 900108, 900108] {
        recovery::void_interrupted_resets(&mut connection, 900001, round)
            .await
            .unwrap();
    }
    let affected: Vec<(i32, String, i32)> = sqlx::query_as(
        r#"SELECT team_service_id,container_id,attempts::integer FROM "AdFlagDeliveryResults"
            WHERE round_id=900108 AND NOT delivered"#,
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(affected, [(900041, "old".to_owned(), 0)]);
    assert_eq!(count().await.unwrap(), 1);
    sqlx::query(r#"UPDATE "TrafficCaptureReconcileRequests" SET applied_at=now(),succeeded=TRUE WHERE generation=11"#)
        .execute(pool).await.unwrap();
    let retry = claim().await.unwrap().unwrap();
    assert_eq!(retry.model.id, job);
    assert_ne!(retry.lease_token, claimed.lease_token);
    recovery::require_current_claim(pool, &retry).await.unwrap();
    assert!(recovery::require_current_claim(pool, &claimed)
        .await
        .is_err());
    assert!(recovery::defer(pool, &claimed, "old", 11).await.is_err());
    drop(connection);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn normal_player_deployment_across_a_tick_keeps_offline_credit() {
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    fixture.seed_capture_owner(false, 60).await;
    sqlx::raw_sql(
        r#"
        UPDATE "GameChallenges" SET ad_self_hosted=FALSE WHERE id=900031;
        UPDATE "AdTeamServices" SET container_id='old',host='',port=0 WHERE id=900041;
        DELETE FROM "AdFlagDeliveryResults" WHERE round_id=900108;
        UPDATE "AdCheckResults" SET sla_credit=NULL,flag_verified=FALSE
          WHERE round_id=900108 AND team_service_id=900041;
        INSERT INTO "ControlPlaneJobs"
          (id,kind,scope_key,game_id,challenge_id,operation_id,fingerprint,status,input)
        VALUES (gen_random_uuid(),'AdActivate','ad-service:900041',900001,900031,gen_random_uuid(),
          'fixture',0,'{"serviceId":900041,"participationId":900021,"playerPolicy":true,
                        "resetPrepared":true,"retiredBackendId":"old"}');
    "#,
    )
    .execute(pool)
    .await
    .unwrap();
    let mut connection = pool.acquire().await.unwrap();
    crate::services::ad::reset::recovery::void_interrupted_resets(&mut connection, 900001, 900108)
        .await
        .unwrap();
    let results: Vec<(i32,i16,bool,bool)> = sqlx::query_as(r#"
        SELECT r.team_service_id, r.status, r.sla_credit=1.0, d.round_id IS NOT NULL
          FROM "AdCheckResults" r LEFT JOIN "AdFlagDeliveryResults" d USING(round_id,team_service_id)
         WHERE r.round_id=900108 ORDER BY r.team_service_id"#)
        .fetch_all(pool).await.unwrap();
    assert_eq!(
        results,
        [(900041, 2, false, false), (900042, 0, true, false)]
    );
    drop(connection);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn admin_reset_exempts_only_an_interrupted_operator_check() {
    for (player, completed, expected) in [(false, false, 4_i16), (true, false, 2), (false, true, 0)]
    {
        let fixture = ad_scoring_fixture().await;
        let pool = &fixture.pool;
        let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
        let job = Uuid::new_v4();
        let lease = Uuid::new_v4();
        fixture.seed_capture_owner(false, 60).await;
        sqlx::raw_sql(
            r#"
            UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
            UPDATE "GameChallenges" SET ad_self_hosted=FALSE WHERE id=900031;
            UPDATE "AdTeamServices" SET container_id='running',host='10.13.40.22' WHERE id=900041;
            UPDATE "AdRounds" SET finalized=FALSE WHERE id=900108;
        "#,
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            r#"UPDATE "AdCheckResults" SET status=0, sla_credit=CASE WHEN $1 THEN 1.0 END
                WHERE round_id=900108 AND team_service_id=900041"#,
        )
        .bind(completed)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "ControlPlaneJobs"
               (id,kind,scope_key,game_id,challenge_id,operation_id,fingerprint,status,
                lease_token,lease_expires_at_utc,input)
               VALUES ($1,'AdReset','ad-service:900041',900001,900031,$1,'fixture',1,
                       $2,now()+interval '1 minute',$3)"#,
        )
        .bind(job)
        .bind(lease)
        .bind(json!({"serviceId":900041,"participationId":900021,"playerPolicy":player}))
        .execute(pool)
        .await
        .unwrap();
        prepare_service_reset(
            &db,
            fixture.game_id,
            900041,
            Some("running"),
            job,
            lease,
            &format!("sha256:{}", "a".repeat(64)),
            "fixture retirement",
        )
        .await
        .unwrap();
        let result: (i16, f64) = sqlx::query_as(
            r#"SELECT status,sla_credit FROM "AdCheckResults"
                WHERE round_id=900108 AND team_service_id=900041"#,
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(result, (expected, if completed { 1.0 } else { 0.0 }));
        // The next round can start while the retiring backend is still held.
        // Exercise the real preparation receipt, including a completed prior check.
        sqlx::raw_sql(
            r#"
            UPDATE "AdRounds" SET finalized=TRUE WHERE id=900108;
            INSERT INTO "AdRounds" (id,game_id,number,start_time_utc,end_time_utc,finalized)
            VALUES (900109,900001,9,now(),now()+interval '1 minute',FALSE);
            INSERT INTO "AdFlags" (round_id,team_service_id,flag,planted_at,checker_qualified,service_weight)
            SELECT 900109,id,'flag{' || lpad(id::text,32,'0') || '}',now(),TRUE,1.0
              FROM "AdTeamServices" WHERE game_id=900001;
            INSERT INTO "AdCheckResults" (round_id,team_service_id,status,checked_at,sla_credit,flag_verified)
            SELECT 900109,id,3,now(),NULL,FALSE FROM "AdTeamServices" WHERE game_id=900001;
            "#,
        ).execute(pool).await.unwrap();
        let mut connection = pool.acquire().await.unwrap();
        for _ in 0..2 {
            crate::services::ad::reset::recovery::void_interrupted_resets(
                &mut connection,
                fixture.game_id,
                900109,
            )
            .await
            .unwrap();
        }
        drop(connection);
        let after: Vec<(i32, i16, Option<f64>)> = sqlx::query_as(
            r#"SELECT team_service_id,status,sla_credit FROM "AdCheckResults"
                WHERE round_id=900109 ORDER BY team_service_id"#,
        )
        .fetch_all(pool)
        .await
        .unwrap();
        assert_eq!(
            after,
            [
                (900041, if player { 2 } else { 4 }, Some(0.0)),
                (900042, 3, None)
            ]
        );
        fixture.cleanup().await;
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn resetting_a_hosted_service_checkpoints_the_exact_retirement_atomically() {
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
    let job = Uuid::new_v4();
    let lease = Uuid::new_v4();
    sqlx::raw_sql(r#"
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
        UPDATE "GameChallenges" SET ad_self_hosted=FALSE WHERE id=900031;
        UPDATE "AdTeamServices" SET container_id='running',host='10.13.40.22' WHERE id=900041;
        UPDATE "AdRounds" SET finalized=FALSE WHERE id=900108;
        UPDATE "AdCheckResults" SET sla_credit=NULL WHERE round_id=900108 AND team_service_id=900041;
    "#).execute(pool).await.unwrap();
    sqlx::query(r#"
        INSERT INTO "ControlPlaneJobs"
            (id,kind,scope_key,game_id,challenge_id,operation_id,fingerprint,status,lease_token,lease_expires_at_utc,input)
        VALUES ($1,'AdReset','ad-service:900041',900001,900031,$1,'fixture',1,$2,now()+interval '1 minute',
                '{"serviceId":900041,"participationId":900021}')
    "#).bind(job).bind(lease).execute(pool).await.unwrap();

    let image = format!("sha256:{}", "a".repeat(64));
    let prepare = |backend, token| {
        prepare_service_reset(
            &db,
            fixture.game_id,
            900041,
            Some(backend),
            job,
            token,
            &image,
            "fixture retirement",
        )
    };
    let read = || {
        sqlx::query_as::<_, (String, i32, String, bool, Value)>(
            r#"
        SELECT s.host,s.port,s.container_id,c.sla_credit IS NULL,j.input
        FROM "AdTeamServices" s
        JOIN "AdCheckResults" c ON c.team_service_id=s.id AND c.round_id=900108
        CROSS JOIN "ControlPlaneJobs" j WHERE s.id=900041 AND j.id=$1
    "#,
        )
        .bind(job)
        .fetch_one(pool)
    };
    let original = read().await.unwrap();
    // A missing, draining or expired owner cannot acknowledge the old backend.
    for owner in [None, Some((true, 60)), Some((false, -1))] {
        if let Some((draining, seconds)) = owner {
            fixture.seed_capture_owner(draining, seconds).await;
        }
        assert!(matches!(
            prepare("running", lease).await,
            Err(crate::utils::error::AppError::ServiceUnavailable(message))
                if message.contains("left unchanged")
        ));
        assert_eq!(read().await.unwrap(), original);
    }
    fixture.seed_capture_owner(false, 60).await;
    assert!(prepare("retired", lease).await.is_err());
    assert!(prepare("running", Uuid::new_v4()).await.is_err());
    assert_eq!(read().await.unwrap(), original);

    // A sibling rollback can own the short game fence on either side of Docker work.
    let sibling = super::super::koth_auth::acquire_engine_game_lock(&db, fixture.game_id)
        .await
        .unwrap();
    let mut pending = Box::pin(prepare("running", lease));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut pending)
            .await
            .is_err(),
        "replacement must wait for the sibling transaction"
    );
    sibling.release().await.unwrap();
    let result = pending.await.unwrap();
    assert_eq!(result.prepared_round_id, Some(900108));
    assert_eq!(result.retired_container_id.as_deref(), Some("running"));
    assert_eq!(result.retired_host, "10.13.40.22");
    assert_eq!(
        result.current_flag.as_deref(),
        Some("flag{00000000000000000000000000000081}")
    );
    assert_eq!(
        read().await.unwrap(),
        (
            String::new(),
            0,
            "running".into(),
            false,
            json!({"serviceId":900041,"participationId":900021,"preparedImageRef":image,"preparedRoundId": 900108, "retiredBackendId": "running", "retiredHost": "10.13.40.22", "resetPrepared": true})
        )
    );
    let unaffected: i64 =
        sqlx::query_scalar(r#"SELECT count(*) FROM "AdCheckResults" WHERE sla_credit=1.0"#)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(unaffected, 15);

    let checkpoint = |token| {
        checkpoint_reset_replacement(
            pool,
            fixture.game_id,
            900041,
            job,
            token,
            None,
            "replacement",
        )
    };
    // A surviving retired backend cannot be displaced by a stale launch.
    assert!(checkpoint(lease).await.is_err());
    sqlx::query(r#"UPDATE "AdTeamServices" SET container_id=NULL WHERE id=900041"#)
        .execute(pool)
        .await
        .unwrap();
    assert!(checkpoint(Uuid::new_v4()).await.is_err());
    let ownership = || {
        sqlx::query_as::<_, (Option<String>, Option<String>)>(
            r#"SELECT s.container_id, j.input->>'replacementBackendId' FROM "AdTeamServices" s
            CROSS JOIN "ControlPlaneJobs" j WHERE s.id=900041 AND j.id=$1"#,
        )
        .bind(job)
        .fetch_one(pool)
    };
    assert_eq!(ownership().await.unwrap(), (None, None));
    for _ in 0..2 {
        checkpoint(lease).await.unwrap();
        assert_eq!(
            ownership().await.unwrap(),
            (Some("replacement".into()), Some("replacement".into()))
        );
    }
    let publish = |lease, input_revision| {
        super::publish_service_reset(
            &db,
            fixture.game_id,
            900041,
            &result.retired_host,
            8080,
            "replacement",
            result.prepared_round_id,
            true,
            Some(&image),
            false,
            None,
            super::ResetPublication {
                previous_worker: None,
                job,
                lease,
                input_revision,
            },
            None,
        )
    };
    let pending = read().await.unwrap();
    assert!(publish(lease, 2).await.is_err());
    assert_eq!(read().await.unwrap(), pending);
    let sibling = super::super::koth_auth::acquire_engine_game_lock(&db, fixture.game_id)
        .await
        .unwrap();
    let mut publication = Box::pin(publish(lease, 1));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut publication)
            .await
            .is_err()
    );
    // The old owner can lose its lease after checkpointing a local backend,
    // including while it waits behind an unrelated game update.
    sqlx::query(r#"UPDATE "ControlPlaneJobs" SET lease_expires_at_utc=now()-interval '1 second' WHERE id=$1"#)
        .bind(job).execute(pool).await.unwrap();
    assert!(
        !crate::services::control_jobs::fail(pool, job, lease, 1, "stale")
            .await
            .unwrap()
    );
    assert!(
        !crate::services::control_jobs::complete(pool, job, lease, 1, json!({}))
            .await
            .unwrap()
    );
    let reclaimed = crate::services::control_jobs::claim_next(
        pool,
        crate::services::control_jobs::ControlJobKind::AdReset,
        std::time::Duration::from_secs(60),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(reclaimed.model.id, job);
    assert_ne!(reclaimed.lease_token, lease);
    sibling.release().await.unwrap();
    assert!(publication.await.is_err());
    assert_eq!(read().await.unwrap(), pending);
    assert_eq!(
        ownership().await.unwrap(),
        (Some("replacement".into()), Some("replacement".into()))
    );
    assert!(publish(reclaimed.lease_token, reclaimed.input_revision)
        .await
        .unwrap());
    assert_eq!(read().await.unwrap().0, original.0);
    fixture.cleanup().await;
}
