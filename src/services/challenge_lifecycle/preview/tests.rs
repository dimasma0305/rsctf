#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::services::player_containers::publication::{
    publish_challenge_container, ChallengeOwner, ChallengePublication,
};
use crate::utils::test_database::TestDatabase;
use axum::http::StatusCode;
use chrono::Utc;
use uuid::Uuid;

fn candidate(id: Uuid) -> ChallengePublication {
    let start = Utc::now();
    ChallengePublication {
        owner: ChallengeOwner::Preview(17),
        id,
        image: "synthetic-image".into(),
        runtime: crate::services::container::ContainerInfo {
            id: format!("preview-{id}"),
            ip: "127.0.0.1".into(),
            port: 8000,
            status: "running".into(),
        },
        is_proxy: true,
        start,
        stop: start + chrono::Duration::hours(2),
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn preview_publication_and_final_game_mutation_share_fences_and_retry_owners() {
    let fixture = TestDatabase::new("preview_control").await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(2))
        .connect_with((*fixture.pool.connect_options()).clone())
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"
        CREATE TABLE "GameChallenges"(id int primary key,game_id int,test_container_id uuid,
            shared_container_id uuid,deletion_pending boolean default false);
        CREATE TABLE "Containers"(
            id uuid primary key,image text,container_id text unique,status smallint,
            started_at timestamptz,expect_stop_at timestamptz,is_proxy boolean,ip text,
            port int, public_ip text,public_port int,game_instance_id int,
            exercise_instance_id int,ad_team_service_id int
        );
        CREATE TABLE "ManagedContainerReapOperations"(container_id uuid primary key);
        INSERT INTO "GameChallenges"(id,game_id) VALUES(17,170),(18,170),(19,171);
    "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    let id = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    lock_for_finalization(&mut tx, 170).await.unwrap();
    let result = publish_challenge_container(&mut tx, candidate(id))
        .await
        .unwrap();
    assert!(!published(&fixture.pool, 170, 17, id, &result.container_id)
        .await
        .unwrap());
    assert_eq!(
        confirm_removed(&fixture.pool, 170, 17)
            .await
            .unwrap_err()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    tx.commit().await.unwrap();

    // Ownership observed before the lifecycle lock must still match.
    let mut tx = pool.begin().await.unwrap();
    lock_for_finalization(&mut tx, 170).await.unwrap();
    let scope = "test-containers-game:170";
    assert!(still_owned(&mut tx, scope, 17, id, &result.container_id)
        .await
        .unwrap());
    assert!(!still_owned(&mut tx, scope, 17, id, "other").await.unwrap());
    assert!(!still_owned(
        &mut tx,
        "test-containers-game:171",
        17,
        id,
        &result.container_id
    )
    .await
    .unwrap());
    sqlx::query(r#"UPDATE "GameChallenges" SET test_container_id=NULL WHERE id=17"#)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(!still_owned(&mut tx, scope, 17, id, &result.container_id)
        .await
        .unwrap());
    tx.rollback().await.unwrap();

    // Lost COMMIT response. Adopt only the exact publication.
    assert!(published(&pool, 170, 17, id, &result.container_id)
        .await
        .unwrap());
    assert_eq!(
        published(&pool, 170, 18, id, &result.container_id)
            .await
            .unwrap_err()
            .status(),
        StatusCode::CONFLICT
    );
    let other = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        publish_challenge_container(&mut tx, candidate(other))
            .await
            .unwrap_err()
            .status(),
        StatusCode::CONFLICT
    );
    tx.rollback().await.unwrap();
    assert!(
        !published(&pool, 170, 17, other, &format!("preview-{other}"))
            .await
            .unwrap()
    );

    // A publication from the gap between the initial sweep and the final
    // transaction blocks deletion even if no reaper has claimed it.
    let mut tx = pool.begin().await.unwrap();
    lock_for_finalization(&mut tx, 170).await.unwrap();
    require_drained(&mut tx, 170, Some(18)).await.unwrap();
    assert_eq!(
        require_drained(&mut tx, 170, None)
            .await
            .unwrap_err()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    tx.rollback().await.unwrap();
    sqlx::query(r#"INSERT INTO "ManagedContainerReapOperations" VALUES($1)"#)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        require_idle(&mut pool.acquire().await.unwrap(), 170, 17)
            .await
            .unwrap_err()
            .status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    sqlx::query(r#"DELETE FROM "Containers" WHERE id=$1"#)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(confirm_removed(&pool, 170, 17).await.is_err());
    sqlx::query(r#"DELETE FROM "ManagedContainerReapOperations" WHERE container_id=$1"#)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    confirm_removed(&pool, 170, 17).await.unwrap();
    let pointer = sqlx::query_scalar::<_, Option<Uuid>>(
        r#"SELECT test_container_id FROM "GameChallenges" WHERE id=17"#,
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(pointer.is_none());
    pool.close().await;
    fixture.close().await;
}
