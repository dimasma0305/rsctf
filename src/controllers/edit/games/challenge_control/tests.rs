use super::*;
use crate::services::ad::scoring::{build_ad_scoreboard, test_fixture::ad_scoring_fixture};
use axum::{
    body::Body,
    http::{Method, Request as HttpRequest, StatusCode},
};
use std::sync::Arc;
use tower::ServiceExt;

#[test]
fn controls_accept_only_the_reviewed_action_and_ticket() {
    let request = json!({
        "expectedRevision": 3,
        "change":{"action":"ChangeType","targetType":"DynamicContainer"},
        "reason":"Correct delivery type"
    });
    assert!(serde_json::from_value::<Request>(request.clone()).is_ok());
    let mut mixed = request;
    mixed["change"]["points"] = json!(1000);
    assert!(serde_json::from_value::<Request>(mixed).is_err());
    for action in ["Reset", "Live"] {
        assert!(serde_json::from_value::<Action>(json!({"action":action})).is_ok());
        assert!(serde_json::from_value::<Action>(json!({"action":action,"points":5})).is_err());
    }
    assert!(serde_json::from_value::<Confirm>(json!({
        "previewId":Uuid::new_v4(), "action":"Reset"
    }))
    .is_err());
}

async fn ticket(
    st: &SharedState,
    actor: &CurrentUser,
    scope: Scope,
    change: Action,
) -> AppResult<Ticket> {
    let challenge = challenge_mutations::load_challenge(st, scope.game, scope.challenge).await?;
    let mut ticket = Ticket {
        id: Uuid::new_v4(),
        request: Request {
            change,
            reason: "Scoring correction".into(),
            expected_revision: challenge.revision,
        },
        digest: String::new(),
        expires: Utc::now() + chrono::Duration::minutes(2),
    };
    let (_, digest) = evaluate(st, actor, scope, &ticket, false).await?;
    ticket.digest = digest;
    Ok(ticket)
}

async fn points(st: &SharedState, game_id: i32) -> AppResult<i64> {
    let mut db = st.pg().acquire().await?;
    let event = update_support::load_game_locked(&mut db, game_id, false).await?;
    drop(db);
    Ok(crate::controllers::game::build_scoreboard(st, &event, true)
        .await?
        .items
        .iter()
        .map(|row| row.score)
        .sum())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_admin_changes_are_scoped_audited_and_reversible() -> anyhow::Result<()> {
    let fixture = ad_scoring_fixture().await;
    let pool = &fixture.pool;
    let st = crate::app_state::AppState::new(
        sea_orm::SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone()),
        Arc::new(crate::models::internal::configs::AppConfig::default()),
        Arc::new(crate::services::cache::InMemoryCache::new()),
        Arc::new(crate::storage::LocalBlobStorage::new(std::env::temp_dir())),
        crate::services::token::TokenService::new(&Uuid::new_v4().to_string(), 60),
        Arc::new(crate::services::container::NoopContainerManager),
    );
    let admin = CurrentUser {
        id: Uuid::from_u128(0x11),
        role: Role::Admin,
        name: "fixture-one".into(),
        security_stamp: "control".into(),
    };
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1,security_stamp=$2 WHERE id=$3"#)
        .bind(admin.role as i16)
        .bind(&admin.security_stamp)
        .bind(admin.id)
        .execute(pool)
        .await?;
    sqlx::raw_sql(r#"
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
        INSERT INTO "GameChallenges" (id,game_id,title,content,category,"Type",is_enabled,
            submission_limit,accepted_count,submission_count,review_status,build_status,
            enable_traffic_capture,enable_shared_container,disable_blood_bonus,original_score,
            min_score_rate,difficulty,score_curve,ad_allow_egress,ad_allow_self_reset,
            ad_ssh_requires_flag,ad_self_hosted,ad_scoring_weight)
        SELECT n,900001,'Question '||n,'',0,0,true,0,1,1,0,0,false,false,true,1000,
            0.25,5.0,0,false,false,false,false,1.0 FROM (VALUES(900032),(900033)) AS ids(n);
        WITH answers AS (
            INSERT INTO "Submissions" (answer,status,submit_time_utc,team_id,participation_id,game_id,challenge_id)
            SELECT 'test',1,now()-interval '10 minutes',900011,900021,900001,n
            FROM (VALUES(900032),(900033)) AS ids(n) RETURNING id,challenge_id
        )
        INSERT INTO "FirstSolves" (submission_id,participation_id,challenge_id)
        SELECT id,900021,challenge_id FROM answers;
    "#).execute(pool).await?;
    let game = fixture.game_id;
    let scope = Scope {
        game,
        challenge: 900032,
    };
    let router = crate::controllers::edit::router().with_state(st.clone());
    for (method, suffix) in [
        (Method::GET, ""),
        (Method::POST, "/preview"),
        (Method::POST, "/apply"),
    ] {
        for (role, status) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some(Role::Monitor), StatusCode::FORBIDDEN),
        ] {
            let mut req = HttpRequest::builder()
                // Exercise each authorization case with an independent client budget.
                .extension(crate::controllers::fixture_peer())
                .method(method.clone())
                .uri(format!(
                    "/api/edit/games/{game}/challenges/900032/control{suffix}"
                ))
                .body(Body::empty())?;
            if let Some(role) = role {
                req.extensions_mut().insert(CurrentUser {
                    role,
                    ..admin.clone()
                });
            }
            assert_eq!(router.clone().oneshot(req).await?.status(), status);
        }
    }
    let total = points(&st, game).await?;
    assert!(total > 0);
    let pending = ticket(&st, &admin, scope, Action::Reset {}).await?;
    assert_eq!(points(&st, game).await?, total);
    let mut revoked = admin.clone();
    revoked.security_stamp = "stale".into();
    assert!(matches!(
        evaluate(&st, &revoked, scope, &pending, true).await,
        Err(AppError::Forbidden)
    ));
    let other = ticket(&st, &admin, scope, Action::Reset {}).await?;
    let (a, b) = tokio::join!(
        evaluate(&st, &admin, scope, &pending, true),
        evaluate(&st, &admin, scope, &other, true)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let applied = if a.is_ok() { &pending } else { &other };
    assert!(evaluate(&st, &admin, scope, applied, true).await.is_err());
    assert_eq!(points(&st, game).await? * 2, total);
    let restore = Action::Restore {
        snapshot_id: applied.id,
    };
    let wrong = Scope {
        game,
        challenge: 900033,
    };
    assert!(ticket(&st, &admin, wrong, restore.clone()).await.is_err());
    let ready = ticket(&st, &admin, scope, restore).await?;
    evaluate(&st, &admin, scope, &ready, true).await?;
    assert_eq!(points(&st, game).await?, total);
    let resume = ticket(&st, &admin, scope, Action::Live {}).await?;
    sqlx::query(
        r#"UPDATE "Games" SET configuration_revision=configuration_revision+1 WHERE id=$1"#,
    )
    .bind(game)
    .execute(pool)
    .await?;
    assert!(matches!(
        evaluate(&st, &admin, scope, &resume, true).await,
        Err(AppError::Conflict(_))
    ));
    let fresh = ticket(&st, &admin, scope, Action::Live {}).await?;
    evaluate(&st, &admin, scope, &fresh, true).await?;
    let ad = Scope {
        game,
        challenge: 900031,
    };
    let ad_before = build_ad_scoreboard(pool, game, true, Utc::now()).await?;
    let hold = ticket(&st, &admin, ad, Action::Reset {}).await?;
    evaluate(&st, &admin, ad, &hold, true).await?;
    let zero = build_ad_scoreboard(pool, game, true, Utc::now()).await?;
    assert!(zero
        .teams
        .iter()
        .all(|team| team.settled_total == 0.0 && team.projected_total == 0.0));
    let restore = ticket(
        &st,
        &admin,
        ad,
        Action::Restore {
            snapshot_id: hold.id,
        },
    )
    .await?;
    evaluate(&st, &admin, ad, &restore, true).await?;
    let restored = build_ad_scoreboard(pool, game, true, Utc::now()).await?;
    for (a, b) in ad_before.teams.iter().zip(&restored.teams) {
        assert_eq!(a.team_id, b.team_id);
        assert!((a.settled_total - b.settled_total).abs() < 1e-8);
    }
    let change = Action::ChangeType {
        target_type: ChallengeType::StaticContainer,
    };
    assert!(ticket(&st, &admin, scope, change.clone()).await.is_err());
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=false WHERE id=$1"#)
        .bind(scope.challenge)
        .execute(pool)
        .await?;
    let approve = ticket(&st, &admin, scope, change).await?;
    evaluate(&st, &admin, scope, &approve, true).await?;
    let converted = challenge_mutations::load_challenge(&st, game, scope.challenge).await?;
    assert_eq!(converted.challenge_type, ChallengeType::StaticContainer);
    assert!(!converted.is_enabled);
    let solves: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM "FirstSolves" WHERE challenge_id IN (900032,900033)"#,
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(solves, 2);
    let history = history(
        State(st.clone()),
        AdminUser(admin),
        Path((game, scope.challenge)),
        Query(Page { offset: 0 }),
    )
    .await?;
    assert_eq!(history.data.len(), 4);
    fixture.cleanup().await;
    Ok(())
}
