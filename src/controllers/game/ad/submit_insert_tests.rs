use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use uuid::Uuid;

use super::{insert_accepted_attack_on, AcceptedAttack, Batch, Item};
use crate::migrations::m0414_submission_credit::UP_SQL;
use crate::services::{
    first_blood,
    static_flags::{GameId, SubmissionId},
};
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType, ParticipationStatus};

const GAME_ID: i32 = 1;
const ATTACKER_ID: i32 = 10;

struct Fixture {
    admin: sqlx::PgPool,
    pool: sqlx::PgPool,
    schema: String,
}

impl Fixture {
    async fn create() -> Self {
        let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
            .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .unwrap();
        let schema = format!("rsctf_ad_submit_insert_{}", Uuid::new_v4().simple());
        sqlx::query(&format!(r#"CREATE SCHEMA "{schema}""#))
            .execute(&admin)
            .await
            .unwrap();
        let options = PgConnectOptions::from_str(&database_url)
            .unwrap()
            .options([("search_path", schema.as_str())]);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::raw_sql(
            r#"
            CREATE TABLE "Games" (
              id INTEGER PRIMARY KEY,
              hidden BOOLEAN NOT NULL,
              freeze_time_utc TIMESTAMPTZ,
              start_time_utc TIMESTAMPTZ NOT NULL,
              end_time_utc TIMESTAMPTZ NOT NULL,
              ad_scoring_paused BOOLEAN NOT NULL,
              ad_flag_lifetime_ticks INTEGER
            );
            CREATE TABLE "Teams" (
              id INTEGER PRIMARY KEY,
              name TEXT NOT NULL
            );
            CREATE TABLE "Participations" (
              id INTEGER PRIMARY KEY,
              game_id INTEGER NOT NULL,
              team_id INTEGER NOT NULL,
              status SMALLINT NOT NULL
            );
            CREATE TABLE "GameChallenges" (
              id INTEGER PRIMARY KEY,
              game_id INTEGER NOT NULL,
              title TEXT NOT NULL,
              is_enabled BOOLEAN NOT NULL,
              review_status SMALLINT NOT NULL,
              "Type" SMALLINT NOT NULL
            );
            CREATE TABLE "AdTeamServices" (
              id INTEGER PRIMARY KEY,
              game_id INTEGER NOT NULL,
              participation_id INTEGER NOT NULL,
              challenge_id INTEGER NOT NULL
            );
            CREATE TABLE "AdRounds" (
              id INTEGER PRIMARY KEY,
              game_id INTEGER NOT NULL,
              number INTEGER NOT NULL,
              finalized BOOLEAN NOT NULL
            );
            CREATE TABLE "AdFlags" (
              id INTEGER PRIMARY KEY,
              round_id INTEGER NOT NULL,
              team_service_id INTEGER NOT NULL
            );
            CREATE TABLE "AdAttacks" (
              id SERIAL PRIMARY KEY,
              round_id INTEGER NOT NULL,
              attacker_participation_id INTEGER NOT NULL,
              victim_team_service_id INTEGER NOT NULL,
              flag_id INTEGER NOT NULL,
              submitted_at TIMESTAMPTZ NOT NULL,
              UNIQUE (attacker_participation_id, flag_id)
            );
            "#,
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::query(
            r#"INSERT INTO "Games"
                 (id, hidden, freeze_time_utc, start_time_utc, end_time_utc,
                  ad_scoring_paused, ad_flag_lifetime_ticks)
               VALUES ($1, FALSE, NULL, now() - interval '1 hour',
                       now() + interval '1 hour', FALSE, 5)"#,
        )
        .bind(GAME_ID)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "Teams" (id, name)
               VALUES (1, 'attacker'), (2, 'victim-a'), (3, 'victim-b')"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "Participations" (id, game_id, team_id, status)
               VALUES ($1, $2, 1, $5), ($3, $2, 2, $5), ($4, $2, 3, $5)"#,
        )
        .bind(ATTACKER_ID)
        .bind(GAME_ID)
        .bind(20_i32)
        .bind(30_i32)
        .bind(ParticipationStatus::Accepted as i16)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "GameChallenges"
                 (id, game_id, title, is_enabled, review_status, "Type")
               VALUES (100, $1, 'service-a', TRUE, $2, $3),
                      (101, $1, 'service-b', TRUE, $2, $3)"#,
        )
        .bind(GAME_ID)
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(ChallengeType::AttackDefense as i16)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(
            r#"
            INSERT INTO "AdTeamServices" (id, game_id, participation_id, challenge_id)
              VALUES (200, 1, 20, 100), (201, 1, 30, 100), (202, 1, 20, 101);
            INSERT INTO "AdRounds" (id, game_id, number, finalized)
              VALUES (300, 1, 7, FALSE);
            INSERT INTO "AdFlags" (id, round_id, team_service_id)
              VALUES (400, 300, 200), (401, 300, 200),
                     (402, 300, 201), (403, 300, 202),
                     (404, 300, 202), (405, 300, 202),
                     (406, 300, 200);
            "#,
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::raw_sql(r#"
           ALTER TABLE "Participations" ADD COLUMN division_id INTEGER;
           ALTER TABLE "GameChallenges" ADD COLUMN deadline_utc TIMESTAMPTZ;
           CREATE TABLE "AspNetUsers" (id UUID PRIMARY KEY,user_name TEXT);
           CREATE TABLE "TeamMembers" (team_id INT,user_id UUID);
           CREATE TABLE "PlayerCredentialOperations" (credential_kind TEXT);
           CREATE TABLE "Divisions" (id INT,game_id INT,default_permissions INT);
           CREATE TABLE "DivisionChallengeConfigs" (division_id INT,challenge_id INT,permissions INT);
           CREATE TABLE "Submissions" (id INT PRIMARY KEY,game_id INT,challenge_id INT,
             participation_id INT,team_id INT,user_id UUID,submit_time_utc TIMESTAMPTZ,status INT);
           CREATE TABLE "FirstSolves" (submission_id INT,challenge_id INT,participation_id INT);
        "#).execute(&pool).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(UP_SQL).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        Self {
            admin,
            pool,
            schema,
        }
    }

    async fn insert(&self, service_id: i32, flag_id: i32) -> Option<AcceptedAttack> {
        let mut connection = self.pool.acquire().await.unwrap();
        insert_accepted_attack_on(&mut connection, ATTACKER_ID, service_id, flag_id, GAME_ID)
            .await
            .unwrap()
    }

    async fn claim(&self, attack: &AcceptedAttack, challenge: i32, user_id: Option<Uuid>) -> bool {
        let mut connection = self.pool.acquire().await.unwrap();
        let batch = Batch {
            game_id: GAME_ID,
            participation_id: ATTACKER_ID,
            team_id: 1,
            user_id,
        };
        let item = Item {
            challenge_id: Some(challenge),
            attack_id: Some(attack.attack_id),
            verdict: "accepted",
        };
        batch.record(&mut connection, &[item]).await.unwrap() == [attack.attack_id]
    }

    async fn cleanup(self) {
        self.pool.close().await;
        sqlx::query(&format!(r#"DROP SCHEMA "{}" CASCADE"#, self.schema))
            .execute(&self.admin)
            .await
            .unwrap();
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn accepted_insert_returns_metadata_and_one_first_blood_across_victims() {
    let fixture = Fixture::create().await;
    sqlx::raw_sql(
        r#"INSERT INTO "AdTeamServices" (id, game_id, participation_id, challenge_id)
             VALUES (203, 1, 10, 100);
           INSERT INTO "AdFlags" (id, round_id, team_service_id) VALUES (407, 300, 203);"#,
    )
    .execute(&fixture.pool)
    .await
    .unwrap();
    assert!(fixture.insert(203, 407).await.is_none());

    let first = fixture.insert(200, 400).await.unwrap();
    assert!(first.broadcast_ok);
    assert_eq!(first.attacker_team, "attacker");
    assert_eq!(first.victim_team.as_deref(), Some("victim-a"));
    assert_eq!(first.challenge_title, "service-a");
    assert!(fixture.claim(&first, 100, None).await);

    assert!(fixture.insert(200, 400).await.is_none(), "dedup lost");
    assert!(
        !fixture
            .claim(
                &fixture.insert(200, 401).await.unwrap(),
                100,
                Some(Uuid::new_v4())
            )
            .await
    );
    assert!(
        !fixture
            .claim(&fixture.insert(201, 402).await.unwrap(), 100, None)
            .await,
        "another victim must not get a second FirstBlood"
    );
    assert!(
        fixture
            .claim(&fixture.insert(202, 403).await.unwrap(), 101, None)
            .await,
        "another challenge must get its own FirstBlood"
    );

    sqlx::query(r#"UPDATE "Games" SET hidden = TRUE WHERE id = $1"#)
        .bind(GAME_ID)
        .execute(&fixture.pool)
        .await
        .unwrap();
    let hidden = fixture.insert(202, 404).await.unwrap();
    assert!(hidden.broadcast_ok);
    assert!(!fixture.claim(&hidden, 101, None).await);

    sqlx::query(
        r#"UPDATE "Games"
              SET hidden = FALSE, freeze_time_utc = now() - interval '1 minute'
            WHERE id = $1"#,
    )
    .bind(GAME_ID)
    .execute(&fixture.pool)
    .await
    .unwrap();
    let frozen = fixture.insert(202, 405).await.unwrap();
    assert!(!frozen.broadcast_ok);
    assert!(!fixture.claim(&frozen, 101, None).await);
    let credits = first_blood::credits(&fixture.pool, GameId(GAME_ID), None)
        .await
        .unwrap();
    assert_eq!(credits.len(), 2);
    assert!(credits.iter().all(|c| c.user_id.is_none()));

    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn concurrent_duplicate_insert_has_exactly_one_winner() {
    let fixture = Fixture::create().await;
    let left_pool = fixture.pool.clone();
    let right_pool = fixture.pool.clone();
    let insert = |pool: sqlx::PgPool| async move {
        let mut connection = pool.acquire().await.unwrap();
        insert_accepted_attack_on(&mut connection, ATTACKER_ID, 200, 406, GAME_ID)
            .await
            .unwrap()
    };
    let (left, right) = tokio::join!(insert(left_pool), insert(right_pool));
    assert_eq!(
        usize::from(left.is_some()) + usize::from(right.is_some()),
        1
    );
    let count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint FROM "AdAttacks"
            WHERE attacker_participation_id = $1 AND flag_id = 406"#,
    )
    .bind(ATTACKER_ID)
    .fetch_one(&fixture.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);

    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn insert_uses_statement_time_across_game_window_boundaries() {
    let fixture = Fixture::create().await;

    sqlx::query(
        r#"UPDATE "Games"
              SET start_time_utc = clock_timestamp() - interval '1 hour',
                  end_time_utc = clock_timestamp() + interval '150 milliseconds'
            WHERE id = $1"#,
    )
    .bind(GAME_ID)
    .execute(&fixture.pool)
    .await
    .unwrap();
    let mut before_end = fixture.pool.begin().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert!(
        insert_accepted_attack_on(&mut before_end, ATTACKER_ID, 200, 400, GAME_ID)
            .await
            .unwrap()
            .is_none(),
        "a transaction opened before game end must not admit a later statement"
    );
    before_end.rollback().await.unwrap();

    sqlx::query(
        r#"UPDATE "Games"
              SET start_time_utc = clock_timestamp() + interval '150 milliseconds',
                  end_time_utc = clock_timestamp() + interval '1 hour'
            WHERE id = $1"#,
    )
    .bind(GAME_ID)
    .execute(&fixture.pool)
    .await
    .unwrap();
    let mut before_start = fixture.pool.begin().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert!(
        insert_accepted_attack_on(&mut before_start, ATTACKER_ID, 200, 401, GAME_ID)
            .await
            .unwrap()
            .is_some(),
        "a statement after game start must not inherit the transaction's earlier timestamp"
    );
    before_start.rollback().await.unwrap();

    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn global_first_blood_concurrent_opponents_rounds_and_full_solves() {
    let f = Fixture::create().await;
    let capture = |attacker, team, victim, flag, player| {
        let pool = f.pool.clone();
        async move {
            let mut tx = pool.begin().await.unwrap();
            let attack = insert_accepted_attack_on(&mut tx, attacker, victim, flag, GAME_ID)
                .await
                .unwrap()
                .unwrap();
            let batch = Batch {
                game_id: GAME_ID,
                participation_id: attacker,
                team_id: team,
                user_id: Some(player),
            };
            let wins = batch
                .record(
                    &mut tx,
                    &[Item {
                        challenge_id: Some(100),
                        attack_id: Some(attack.attack_id),
                        verdict: "accepted",
                    }],
                )
                .await
                .unwrap();
            tx.commit().await.unwrap();
            (wins.len(), team, player)
        }
    };
    let (a, b) = tokio::join!(
        capture(10, 1, 200, 400, Uuid::new_v4()),
        capture(20, 2, 201, 402, Uuid::new_v4())
    );
    assert_eq!(a.0 + b.0, 1);
    let winner = if a.0 == 1 { a } else { b };
    sqlx::raw_sql(
        r#"INSERT INTO "AdRounds" VALUES (301,1,8,false);
        INSERT INTO "GameChallenges" (id,game_id,title,is_enabled,review_status,"Type")
            VALUES (102,1,'full',true,0,0);
        INSERT INTO "Submissions" VALUES (10,1,102,10,1,NULL,now(),4),
            (11,1,102,20,2,NULL,now(),1),(12,1,102,30,3,NULL,now(),1);
        INSERT INTO "FirstSolves" VALUES (11,102,20),(12,102,30);
    "#,
    )
    .execute(&f.pool)
    .await
    .unwrap();
    assert_eq!(capture(10, 1, 200, 401, Uuid::new_v4()).await.0, 0);
    let pool = &f.pool;
    let claim = |id: SubmissionId| async move {
        let mut c = pool.acquire().await.unwrap();
        first_blood::claim_solve(&mut c, id).await.unwrap()
    };
    assert!(!claim(SubmissionId(10)).await);
    let (left, right) = tokio::join!(claim(SubmissionId(11)), claim(SubmissionId(12)));
    assert_ne!(left, right);
    assert!(!claim(SubmissionId(11)).await);
    let credits = first_blood::credits(&f.pool, GameId(GAME_ID), None)
        .await
        .unwrap();
    assert_eq!(credits.len(), 2);
    assert_eq!(
        (credits[0].team_id, credits[0].user_id),
        (winner.1, Some(winner.2))
    );
    assert_eq!(credits[1].user_id, None);
    assert!(first_blood::credits(
        &f.pool,
        GameId(GAME_ID),
        Some(chrono::Utc::now() - chrono::Duration::minutes(2))
    )
    .await
    .unwrap()
    .is_empty());
    f.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn global_first_blood_upgrade_preserves_team_only_evidence() {
    let f = Fixture::create().await;
    let first = f.insert(200, 400).await.unwrap();
    f.insert(201, 402).await.unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(UP_SQL).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let row: (i32, Option<Uuid>) =
        sqlx::query_as(r#"SELECT attack_id,user_id FROM "ChallengeFirstBloods""#)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(row, (first.attack_id, None));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdAttacks""#)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        2
    );
    f.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn global_first_blood_maximum_batches_at_fixed_rate_preserve_every_ordinal() {
    let f = Fixture::create().await;
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(50));
    let mut jobs = tokio::task::JoinSet::new();
    for _ in 0..40 {
        tick.tick().await;
        let pool = f.pool.clone();
        jobs.spawn(async move {
            let batch = Batch {
                game_id: GAME_ID,
                participation_id: ATTACKER_ID,
                team_id: 1,
                user_id: None,
            };
            let mut c = pool.acquire().await.unwrap();
            batch.closed(&mut c, 100, "paused").await.unwrap();
        });
    }
    while let Some(job) = jobs.join_next().await {
        job.unwrap();
    }
    let result: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT count(*),count(DISTINCT batch_id),
        count(DISTINCT item_index) FROM "AdSubmissionEvidence" WHERE verdict='paused'"#,
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(result, (4000, 40, 100));
    assert!(first_blood::credits(&f.pool, GameId(GAME_ID), None)
        .await
        .unwrap()
        .is_empty());
    f.cleanup().await;
}
