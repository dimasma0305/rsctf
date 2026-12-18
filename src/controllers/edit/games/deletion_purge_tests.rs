use super::super::{deletion_handlers::authorize_purge, fence_game_for_purge};
use super::{fence_game_for_deletion, DeletionFenceHarness};

#[test]
fn purge_requires_both_super_admin_and_operator_opt_in() {
    use crate::utils::enums::Role;

    for role in [Role::Banned, Role::User, Role::Monitor, Role::Admin] {
        assert_eq!(
            authorize_purge(role, true).unwrap_err().status(),
            axum::http::StatusCode::FORBIDDEN
        );
    }
    assert!(authorize_purge(Role::SuperAdmin, false).is_err());
    assert!(authorize_purge(Role::SuperAdmin, true).is_ok());
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_purge_handler_enforces_role_title_revision_and_replay() {
    use crate::controllers::edit::games::deletion_handlers::purge_game;
    use crate::controllers::edit::GamePurgeModel;
    use crate::middlewares::privilege_authentication::{AdminUser, CurrentUser};
    use crate::services::git_sync::repository_fixture;
    use crate::utils::enums::Role;
    use axum::{
        extract::{Path, State},
        Json,
    };
    use std::sync::Arc;

    let mut fixture = repository_fixture().await;
    tokio::fs::create_dir_all(&fixture.root).await.unwrap();
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    Arc::make_mut(&mut state.config).allow_competition_history_purge = true;
    let id = fixture.game.id;
    sqlx::query(
        r#"UPDATE "Games" SET hidden=false, start_time_utc=now()-interval '1 hour' WHERE id=$1"#,
    )
    .bind(id)
    .execute(fixture.state.pg())
    .await
    .unwrap();
    let user_id = uuid::Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "AspNetUsers"
        (id,user_name,normalized_user_name,email_confirmed,security_stamp,
         phone_number_confirmed,two_factor_enabled,lockout_enabled,access_failed_count,
         role,ip,last_signed_in_utc,last_visited_utc,register_time_utc,bio,real_name,std_number,exercise_visible)
        VALUES ($1,'purge-qa','PURGE-QA',true,'fixture',false,false,false,0,4,'',now(),now(),now(),'','','',true)"#)
        .bind(user_id).execute(fixture.state.pg()).await.unwrap();
    let actor = |role| {
        AdminUser(CurrentUser {
            id: user_id,
            name: "purge-qa".into(),
            role,
            security_stamp: "fixture".into(),
        })
    };
    let request = GamePurgeModel {
        operation_id: uuid::Uuid::new_v4(),
        expected_configuration_revision: fixture.game.configuration_revision,
        confirmation_title: fixture.game.title.clone(),
    };
    let run = |role, request| {
        purge_game(
            State(fixture.state.clone()),
            actor(role),
            Path(id),
            Json(request),
        )
    };
    assert_eq!(
        run(Role::Admin, request.clone())
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::FORBIDDEN
    );
    let mut stale = request.clone();
    stale.expected_configuration_revision += 1;
    assert_eq!(
        run(Role::SuperAdmin, stale).await.unwrap_err().status(),
        axum::http::StatusCode::CONFLICT
    );
    let mut wrong = request.clone();
    wrong.confirmation_title.push(' ');
    assert_eq!(
        run(Role::SuperAdmin, wrong).await.unwrap_err().status(),
        axum::http::StatusCode::BAD_REQUEST
    );
    assert!(
        !sqlx::query_scalar::<_, bool>(r#"SELECT deletion_pending FROM "Games" WHERE id=$1"#)
            .bind(id)
            .fetch_one(fixture.state.pg())
            .await
            .unwrap()
    );
    run(Role::SuperAdmin, request.clone()).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT count(*) FROM "Games" WHERE id=$1"#)
            .bind(id)
            .fetch_one(fixture.state.pg())
            .await
            .unwrap(),
        0
    );
    run(Role::SuperAdmin, request.clone()).await.unwrap();
    assert_eq!(
        run(Role::Admin, request.clone())
            .await
            .unwrap_err()
            .status(),
        axum::http::StatusCode::FORBIDDEN
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            r#"SELECT count(*) FROM "GamePurgeOperations" WHERE game_id=$1 AND status=1"#
        )
        .bind(id)
        .fetch_one(fixture.state.pg())
        .await
        .unwrap(),
        1
    );
    drop(fixture.state);
    fixture.test_db.close().await;
    tokio::fs::remove_dir_all(fixture.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn explicit_purge_fence_blocks_new_play_but_accepts_existing_evidence() {
    let harness = DeletionFenceHarness::new().await;
    harness.add_game(7, true, true).await;
    harness.add_game(8, true, false).await;
    sqlx::query(r#"INSERT INTO "Submissions" VALUES (71, 7, 70, 700)"#)
        .execute(&harness.pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "AdRounds" VALUES (72, 7)"#)
        .execute(&harness.pool)
        .await
        .unwrap();

    let mut purge = harness.pool.begin().await.unwrap();
    fence_game_for_purge(&mut purge, 7).await.unwrap();
    purge.commit().await.unwrap();

    let enabled: Vec<(i32, bool)> =
        sqlx::query_as(r#"SELECT game_id, is_enabled FROM "GameChallenges" ORDER BY game_id"#)
            .fetch_all(&harness.pool)
            .await
            .unwrap();
    assert_eq!(enabled, [(7, false), (8, true)]);

    let state: (bool, bool, bool, bool) = sqlx::query_as(
        r#"SELECT deletion_pending, hidden, NOT practice_mode,
                  freeze_time_utc IS NULL
             FROM "Games" WHERE id = 7"#,
    )
    .fetch_one(&harness.pool)
    .await
    .unwrap();
    assert_eq!(state, (true, true, true, true));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(r#"SELECT COUNT(*) FROM "Submissions" WHERE game_id = 7"#)
            .fetch_one(&harness.pool)
            .await
            .unwrap(),
        1,
        "the fence must not erase evidence before atomic cleanup"
    );
    harness.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn ordinary_delete_cannot_finish_a_pending_purge_even_without_evidence() {
    let harness = DeletionFenceHarness::new().await;
    harness.add_game(8, true, false).await;
    let mut purge = harness.pool.begin().await.unwrap();
    sqlx::query(r#"INSERT INTO "GamePurgeOperations" VALUES (8, 0)"#)
        .execute(&mut *purge)
        .await
        .unwrap();
    fence_game_for_purge(&mut purge, 8).await.unwrap();
    purge.commit().await.unwrap();
    let mut ordinary = harness.pool.begin().await.unwrap();
    assert!(fence_game_for_deletion(&mut ordinary, 8).await.is_err());
    ordinary.rollback().await.unwrap();
    let mut retry = harness.pool.begin().await.unwrap();
    fence_game_for_purge(&mut retry, 8).await.unwrap();
    retry.commit().await.unwrap();
    harness.cleanup().await;
}
