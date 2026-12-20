#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::utils::test_database::TestDatabase;
use std::time::Duration;

const TEAM: TeamId = TeamId(491571);

async fn event_view(pool: &sqlx::PgPool) -> (String, Option<String>, bool, i64, Option<i64>) {
    sqlx::query_as(
        r#"SELECT t.name,t.bio,t.locked,t.profile_revision,i.profile_revision
          FROM "Games" g JOIN "Participations" p ON p.game_id=g.id
          JOIN "Teams" t ON t.id=p.team_id
          LEFT JOIN "TeamProfileInvalidations" i ON i.team_id=t.id
         WHERE g.id=7 AND t.id=$1"#,
    )
    .bind(TEAM.0)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn admin_profile_single_checkout_cancellation_commit_failure_and_competing_patches() {
    let fixture = TestDatabase::new("team_profile_mutation").await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(2))
        .connect_with((*fixture.pool.connect_options()).clone())
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"
        CREATE TABLE "Teams"(id int primary key, name text unique, bio text, avatar_hash text,
            locked boolean, captain_id uuid, deletion_pending boolean default false);
        CREATE TABLE "TeamMembers"(team_id int, user_id uuid);
        CREATE TABLE "AspNetUsers"(id uuid primary key);
        CREATE TABLE "Games"(id int primary key, end_time_utc timestamptz);
        CREATE TABLE "Participations"(game_id int,team_id int,status smallint);
        INSERT INTO "Games" VALUES (7,now()+interval '1 hour');
    "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(crate::migrations::TEAM_PROFILE_SQL)
        .execute(&pool)
        .await
        .unwrap();
    let member = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "Teams"(id,name,locked,captain_id) VALUES($1,'before',false,gen_random_uuid())"#)
        .bind(TEAM.0).execute(&pool).await.unwrap();
    sqlx::query(r#"INSERT INTO "TeamMembers" VALUES($1,$2)"#)
        .bind(TEAM.0)
        .bind(member)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "Participations" VALUES(7,$1,1)"#)
        .bind(TEAM.0)
        .execute(&pool)
        .await
        .unwrap();
    let before = event_view(&pool).await;
    assert_eq!(before, ("before".into(), None, false, 0, None));

    // Interrupt a real owner after both writes. A reader on another replica
    // sees the old profile and no effect while the transaction is open.
    let (ready, started) = tokio::sync::oneshot::channel();
    let task = tokio::spawn({
        let pool = pool.clone();
        async move {
            let mut lock = acquire_roster_mutation(&pool, TEAM.0).await.unwrap();
            let db = lock.transaction_mut();
            let old = load_profile(db, TEAM.0, true).await.unwrap();
            assert!(is_member(db, TEAM, member).await.unwrap());
            assert!(has_active_game(db, TEAM).await.unwrap());
            write_profile(db, &old, "cancelled", None, true)
                .await
                .unwrap();
            ready.send(()).unwrap();
            std::future::pending::<()>().await;
            lock.release().await.unwrap();
        }
    });
    tokio::time::timeout(Duration::from_secs(5), started)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event_view(&fixture.pool).await, before);
    let Err(busy) = acquire_profile_mutation(&pool, TEAM.0).await else {
        panic!("a concurrent profile writer crossed the roster fence");
    };
    assert_eq!(busy.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(event_view(&pool).await, before);

    // Reject only at COMMIT. Nothing may escape via an independent write.
    sqlx::raw_sql(r#"CREATE TABLE allowed_revision(id bigint PRIMARY KEY);
        ALTER TABLE "TeamProfileInvalidations" ADD CONSTRAINT force_failed_commit
            FOREIGN KEY(profile_revision) REFERENCES allowed_revision(id) DEFERRABLE INITIALLY DEFERRED;"#)
        .execute(&pool).await.unwrap();
    assert!(
        admin_edit(&pool, TEAM, Some("rolled back"), None, Some(true))
            .await
            .is_err()
    );
    assert_eq!(event_view(&pool).await, before);
    sqlx::query(r#"ALTER TABLE "TeamProfileInvalidations" DROP CONSTRAINT force_failed_commit"#)
        .execute(&pool)
        .await
        .unwrap();

    let (rename, other) = tokio::join!(
        admin_edit(&pool, TEAM, Some("  after  "), None, None),
        admin_edit(&pool, TEAM, None, Some("team bio"), Some(true))
    );
    assert!(rename.unwrap() && other.unwrap());
    let after = ("after".into(), Some("team bio".into()), true, 2, Some(2));
    assert_eq!(event_view(&pool).await, after);
    assert!(!admin_edit(&pool, TEAM, Some("after"), None, Some(true))
        .await
        .unwrap());
    sqlx::query(r#"UPDATE "Teams" SET deletion_pending=true WHERE id=$1"#)
        .bind(TEAM.0)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        admin_edit(&pool, TEAM, Some("forbidden"), None, None)
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::CONFLICT
    );
    assert_eq!(event_view(&pool).await, after);
    pool.close().await;
    fixture.close().await;
}
