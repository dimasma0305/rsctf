use super::*;
use crate::utils::enums::Role;

async fn grant(router: &Router, user: &CurrentUser, challenge: i32, tree: &str) -> StatusCode {
    request(
        router,
        "POST",
        challenge,
        "dev-playtest-unlock",
        Some(user),
        Body::from(serde_json::json!({"treeId": tree}).to_string()),
    )
    .await
    .status()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn dev_grant_is_scoped_and_audit_failure_rolls_back() {
    let Fixture {
        db,
        state,
        mut user,
        source,
    } = fixture().await;
    let tree = PatchManifest::from_zip(&source).unwrap().tree_id();
    sqlx::raw_sql(
        r#"
        DELETE FROM "AdPatchUnlocks";
        ALTER TABLE "Teams" ADD COLUMN name text DEFAULT 'Playtest';
        ALTER TABLE "AspNetUsers" ADD COLUMN user_name text DEFAULT 'player';
        UPDATE "AspNetUsers" SET role=3;
        CREATE TABLE "Logs" (time_utc timestamptz, level text, logger text, message text,
                              user_name text, status text CHECK (status='blocked'));
    "#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let base = super::super::super::web_router();
    let off = base.clone().with_state(state.clone());
    let scoped = |s| {
        let scope = playtest::Scope::parse(s)
            .unwrap()
            .on_fixture(db.pool.connect_options().get_database().unwrap());
        playtest::scoped(base.clone(), scope).with_state(state.clone())
    };
    let router = scoped("1:2:player:10");
    assert_eq!(
        grant(&router, &user, 10, &tree).await,
        StatusCode::FORBIDDEN
    );
    user.role = Role::Admin;
    let wrong_database = playtest::scoped(
        base.clone(),
        playtest::Scope::parse("1:2:player:10")
            .unwrap()
            .on_fixture("unrelated_database"),
    )
    .with_state(state.clone());
    assert_eq!(
        grant(&wrong_database, &user, 10, &tree).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(grant(&off, &user, 10, &tree).await, StatusCode::NOT_FOUND);
    for invalid in [
        "1:5:player:10",
        "1:2:other:10",
        "2:2:player:10",
        "1:2:player:12",
    ] {
        assert_eq!(
            grant(&scoped(invalid), &user, 10, &tree).await,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        grant(&router, &user, 10, "stale").await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        grant(&router, &user, 10, &tree).await,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "AdPatchUnlocks""#)
            .fetch_one(&db.pool)
            .await
            .unwrap(),
        0
    );
    sqlx::query(r#"ALTER TABLE "Logs" DROP CONSTRAINT "Logs_status_check""#)
        .execute(&db.pool)
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            grant(&router, &user, 10, &tree).await,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i32>(r#"SELECT service_id FROM "AdPatchUnlocks""#)
            .fetch_all(&db.pool)
            .await
            .unwrap(),
        [20]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            r#"SELECT count(*) FROM "Logs" WHERE logger='DevPlaytestUnlock' AND user_name='player'"#
        )
        .fetch_one(&db.pool)
        .await
        .unwrap(),
        2
    );
    db.close().await;
}
