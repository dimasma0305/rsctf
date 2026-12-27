use super::*;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn team_limit_preserves_existing_imports_and_rolls_back_new_assignments() {
    let harness = Harness::new().await;
    let user = Uuid::new_v4();
    insert_user(
        &harness.pool,
        user,
        "player",
        "player@example.test",
        Role::User,
        "original",
        "stamp",
    )
    .await;
    sqlx::query(
        r#"INSERT INTO "Teams" (id, name, invite_token, captain_id)
           SELECT n, 'team-' || n, 'invite-' || n, gen_random_uuid()
             FROM generate_series(11, 21) n"#,
    )
    .execute(&harness.pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "TeamMembers" (team_id, user_id)
           SELECT id, $1 FROM "Teams" WHERE id BETWEEN 11 AND 20"#,
    )
    .bind(user)
    .execute(&harness.pool)
    .await
    .unwrap();

    let replay = provision_explicit_user(
        &harness.pool,
        explicit_write("PLAYER", "PLAYER@EXAMPLE.TEST", "accepted"),
        Some("team-20"),
        Some(20),
    )
    .await
    .unwrap();
    assert_eq!(replay.team_id, Some(20));
    for (name, id) in [("team-21", Some(21)), ("another-team", None)] {
        let error = provision_explicit_user(
            &harness.pool,
            explicit_write("PLAYER", "PLAYER@EXAMPLE.TEST", "rejected"),
            Some(name),
            id,
        )
        .await
        .unwrap_err();
        assert_eq!(error.status(), axum::http::StatusCode::BAD_REQUEST);
        assert!(error.to_string().contains("at most 10 teams"));
    }
    let state: (String, i64, i64) = sqlx::query_as(
        r#"SELECT password_hash,
                  (SELECT COUNT(*) FROM "TeamMembers" WHERE user_id = $1),
                  (SELECT COUNT(*) FROM "Teams" WHERE captain_id = $1)
             FROM "AspNetUsers" WHERE id = $1"#,
    )
    .bind(user)
    .fetch_one(&harness.pool)
    .await
    .unwrap();
    assert_eq!(state, (String::from("accepted"), 10, 0));
    harness.cleanup().await;
}
