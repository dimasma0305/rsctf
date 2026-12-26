//! Exercise real admission, rotation and adjudication against a migrated event.
use crate::services::{
    ad::{reset_fixture::runtime_state, scoring::test_fixture::ad_scoring_fixture},
    container::NoopContainerManager,
};
use crate::utils::enums::Role;
use anyhow::Context;
use axum::{body::Body, http::Request, Router};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

async fn call(
    app: &Router,
    token: &str,
    path: &str,
    body: Value,
    status: u16,
) -> anyhow::Result<Value> {
    let response = app
        .clone()
        .oneshot(
            Request::post(format!("/api/Game/900001/Ad/{path}"))
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::from(body.to_string()))?,
        )
        .await?;
    assert_eq!(response.status().as_u16(), status);
    if status != 200 {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 16384).await?,
    )?)
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn attribution_personal_shared_session_and_replay_on_migrated_event() -> anyhow::Result<()> {
    let fixture = ad_scoring_fixture().await;
    let db = &fixture.pool;
    let state = runtime_state(db, Arc::new(NoopContainerManager));
    let app = crate::controllers::game::ad::web_router().with_state(state.clone());
    sqlx::raw_sql(r#"
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour',ad_flag_lifetime_ticks=4;
        UPDATE "AdRounds" SET finalized=FALSE WHERE number=8;
        INSERT INTO "UserParticipations"(user_id,game_id,team_id,participation_id)
          SELECT captain_id,900001,id,900022 FROM "Teams" WHERE id=900012;
        INSERT INTO "IdentityObservations"
          (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source,observed_at_utc)
          SELECT captain_id,900001,id,900022,'Fingerprint',decode(repeat('b',64),'hex'),'fixture','GameJoin',clock_timestamp()
          FROM "Teams" WHERE id=900012;
    "#).execute(db).await?;
    let captain: Uuid = sqlx::query_scalar(
        r#"UPDATE "AspNetUsers" SET role=$1,security_stamp='attribution-test'
        WHERE id=(SELECT captain_id FROM "Teams" WHERE id=900012) RETURNING id"#,
    )
    .bind(Role::User as i16)
    .fetch_one(db)
    .await?;
    let jwt = state
        .token
        .issue(captain, Role::User, "fixture-two", "attribution-test")?;
    let op = |rev| json!({"operationId":Uuid::new_v4(),"expectedRevision":rev});
    let personal = "Token?personal=true";
    let operation = op(0);
    let first = call(&app, &jwt, personal, operation.clone(), 200).await?;
    let retry = call(&app, &jwt, personal, operation, 200).await?;
    let token = first["token"]
        .as_str()
        .context("missing issued credential")?;
    assert!(retry["token"].as_str() == Some(token));
    let shared = call(&app, &jwt, "Token", op(0), 200).await?;
    let shared = shared["token"]
        .as_str()
        .context("missing issued credential")?;
    let flag = |n| format!("flag{{{n:032}}}");
    let batch = json!({"flags":[flag(81),flag(81),"malformed",flag(999)]});
    assert_eq!(
        call(&app, token, "Submit", batch.clone(), 200).await?["acceptedCount"],
        1
    );
    assert_eq!(
        call(&app, &jwt, "Submit", json!({"flags":[flag(71)]}), 200).await?["acceptedCount"],
        1
    );
    assert_eq!(
        call(&app, shared, "Submit", json!({"flags":[flag(61)]}), 200).await?["acceptedCount"],
        1
    );
    assert_eq!(
        call(&app, shared, "Submit", json!({"flags":[flag(81)]}), 200).await?["acceptedCount"],
        0
    );
    let rotated = call(&app, &jwt, personal, op(1), 200).await?;
    call(&app, token, "Submit", batch, 401).await?;

    let rows: Vec<(Option<Uuid>, Option<i32>, String, i16)> = sqlx::query_as(
        r#"SELECT user_id,challenge_id,verdict,item_index FROM "AdSubmissionEvidence"
            WHERE game_id=900001 AND participation_id=900022 AND team_id=900012
            ORDER BY submitted_at,item_index"#,
    )
    .fetch_all(db)
    .await?;
    assert_eq!(rows.len(), 7);
    assert_eq!(rows.iter().filter(|r| r.0 == Some(captain)).count(), 5);
    assert_eq!(rows.iter().filter(|r| r.0.is_none()).count(), 2);
    assert_eq!(
        rows.iter()
            .filter(|r| r.2 == "accepted" && r.1 == Some(900031))
            .count(),
        3
    );
    assert!(rows
        .iter()
        .any(|r| r.2 == "duplicate" && r.3 == 1 && r.1 == Some(900031)));
    assert!(rows
        .iter()
        .any(|r| r.2 == "rejected" && r.3 == 2 && r.1.is_none()));
    assert!(rows
        .iter()
        .any(|r| r.2 == "wrong" && r.3 == 3 && r.1.is_none()));
    let winner: (i32, Option<Uuid>) = sqlx::query_as(
        r#"SELECT team_id,user_id FROM "ChallengeFirstBloods" WHERE game_id=900001"#,
    )
    .fetch_one(db)
    .await?;
    assert_eq!(winner, (900012, Some(captain)));
    let event = crate::controllers::game::load_game_cached(&state, 900001).await?;
    let board = crate::controllers::game::build_combined_scoreboard(&state, &event, false).await?;
    assert_eq!(
        board
            .items
            .iter()
            .find(|row| row.id == 900012)
            .context("missing winning team")?
            .first_bloods,
        1
    );
    assert_eq!(board.individual_first_bloods.len(), 1);
    assert_eq!(board.individual_first_bloods[0].name, "fixture-two");
    let revoke = Request::delete("/api/Game/900001/Ad/Token?personal=true")
        .header("authorization", format!("Bearer {jwt}"))
        .header("content-type", "application/json")
        .body(Body::from(op(2).to_string()))?;
    assert_eq!(app.clone().oneshot(revoke).await?.status(), 200);
    call(
        &app,
        rotated["token"]
            .as_str()
            .context("missing issued credential")?,
        "Submit",
        json!({"flags":[flag(81)]}),
        401,
    )
    .await?;
    // A personal rotation and revocation must leave shared automation usable.
    call(&app, shared, "Submit", json!({"flags":[flag(81)]}), 200).await?;
    let revoked = call(&app, &jwt, personal, op(3), 200).await?;
    sqlx::query(r#"UPDATE "AspNetUsers" SET security_stamp='changed' WHERE id=$1"#)
        .bind(captain)
        .execute(db)
        .await?;
    call(
        &app,
        revoked["token"]
            .as_str()
            .context("missing issued credential")?,
        "Submit",
        json!({"flags":[flag(81)]}),
        401,
    )
    .await?;
    fixture.cleanup().await;
    Ok(())
}
