#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::utils::test_database::TestDatabase;
use axum::http::StatusCode;

const TEAM: TeamId = TeamId(825146);

async fn prepare(pool: &PgPool) -> AppResult<Claim> {
    let mut roster = acquire_roster_mutation(pool, TEAM.0).await?;
    let parts = scopes(roster.transaction_mut(), TEAM).await?;
    let current = claim(roster.transaction_mut(), TEAM, parts).await?;
    roster.release().await?;
    Ok(current)
}

async fn finish(pool: &PgPool, current: &Claim) -> AppResult<()> {
    let mut roster = acquire_roster_mutation(pool, TEAM.0).await?;
    current.consume(roster.transaction_mut()).await?;
    roster.release().await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn removal_lease_fences_reissue_stale_cleanup_and_changed_participations() {
    let fixture = TestDatabase::new("team_removal").await;
    let pool = &fixture.pool;
    sqlx::raw_sql(r#"
      CREATE TABLE "Teams"(id int primary key,invite_revision bigint NOT NULL DEFAULT 1,invite_token text);
      CREATE TABLE "Participations"(id int PRIMARY KEY,team_id int,game_id int);
      INSERT INTO "Teams"(id) VALUES(825146),(825147);
      INSERT INTO "Participations" VALUES(1,825146,41);
    "#).execute(pool).await.unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(crate::migrations::m0411_team_removal_leases::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
    }
    let abandoned = prepare(pool).await.unwrap();
    {
        let mut observer = pool.acquire().await.unwrap();
        assert_eq!(
            require_bundle_available(&mut observer, TEAM)
                .await
                .unwrap_err()
                .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        require_bundle_available(&mut observer, TeamId(825147))
            .await
            .unwrap();
    }
    let Err(busy) = prepare(pool).await else {
        panic!("a second remover took a live lease")
    };
    assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
    sqlx::query(r#"UPDATE "TeamRemovalLeases" SET expires_at_utc=now()-interval '1 second'"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        finish(pool, &abandoned).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    require_bundle_available(&mut pool.acquire().await.unwrap(), TEAM)
        .await
        .unwrap();
    let replacement = prepare(pool).await.unwrap();
    abandoned.cancel(pool).await;
    assert_eq!(
        finish(pool, &abandoned).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT invite_revision FROM "Teams" WHERE id=$1"#)
            .bind(TEAM.0)
            .fetch_one(pool)
            .await
            .unwrap(),
        3
    );

    // Another replica registers a team for a game during the external wait.
    sqlx::query(r#"INSERT INTO "Participations" VALUES(2,825146,43)"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        finish(pool, &replacement).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    replacement.cancel(pool).await;
    let valid = prepare(pool).await.unwrap();
    finish(pool, &valid).await.unwrap();
    assert_eq!(
        finish(pool, &valid).await.unwrap_err().status(),
        StatusCode::CONFLICT
    );
    require_bundle_available(&mut pool.acquire().await.unwrap(), TEAM)
        .await
        .unwrap();
    fixture.close().await;
}
