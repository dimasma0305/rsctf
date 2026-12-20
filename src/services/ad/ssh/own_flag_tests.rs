#![cfg(test)]

use super::validate_ssh_access;
use crate::services::ad::reset_fixture::runtime_state;
use crate::services::ad::scoring::test_fixture::ad_scoring_fixture;
use crate::services::container::NoopContainerManager;
use crate::utils::enums::Role;
use axum::{body::Body, http::Request, Router};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;
use uuid::Uuid;

async fn request(app: &Router, token: &str, payload: Option<Value>) -> Value {
    let request = match payload {
        Some(body) => Request::post("/api/Game/900001/Ad/Submit")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(body.to_string())),
        None => Request::get("/api/Game/900001/Ad/State")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty()),
    };
    let response = app.clone().oneshot(request.unwrap()).await.unwrap();
    assert_eq!(response.status(), 200);
    serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 16384)
            .await
            .unwrap(),
    )
    .unwrap()
}

async fn advance(db: &sqlx::PgPool, number: i32) -> String {
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=TRUE WHERE NOT finalized"#)
        .execute(db)
        .await
        .unwrap();
    let round_id: i32 = sqlx::query_scalar(r#"INSERT INTO "AdRounds"
        (game_id, number, start_time_utc, end_time_utc, finalized, flags_published_at)
        VALUES(900001,$1,clock_timestamp(),clock_timestamp()+interval '1 minute',FALSE,clock_timestamp())
        RETURNING id"#)
        .bind(number).fetch_one(db).await.unwrap();
    sqlx::query_scalar(
        r#"INSERT INTO "AdFlags"
        (round_id,team_service_id,flag,planted_at,checker_qualified,service_weight)
        VALUES($1,900041,$2,clock_timestamp(),TRUE,1.0) RETURNING flag"#,
    )
    .bind(round_id)
    .bind(format!("flag{{{:032}}}", 100 + number))
    .fetch_one(db)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn own_flag_is_private_unscored_team_scoped_and_expires_at_the_bastion() {
    let fixture = ad_scoring_fixture().await;
    let db = &fixture.pool;
    let state = runtime_state(db, Arc::new(NoopContainerManager));
    let app = crate::controllers::game::ad::web_router().with_state(state.clone());
    sqlx::raw_sql(r#"
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour', ad_flag_lifetime_ticks=2;
        UPDATE "GameChallenges" SET ad_ssh_requires_flag=TRUE, ad_self_hosted=FALSE;
        INSERT INTO "GameChallenges"
        SELECT (jsonb_populate_record(NULL::"GameChallenges",to_jsonb(c) || '{"id":900032,"title":"Other"}')).*
          FROM "GameChallenges" c WHERE id=900031;
        UPDATE "AdRounds" SET finalized=FALSE WHERE number=8;
        INSERT INTO "UserParticipations"(user_id,game_id,team_id,participation_id)
        SELECT captain_id,900001,id,900021 FROM "Teams" WHERE id=900011;
        INSERT INTO "IdentityObservations"
          (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source,observed_at_utc)
        SELECT captain_id,900001,id,900021,'Fingerprint',decode(repeat('a',64),'hex'),'fixture','GameJoin',clock_timestamp()
          FROM "Teams" WHERE id=900011;
        INSERT INTO "AdSshKeys"(id,participation_id,algorithm,public_key,fingerprint,platform_generated,created_at_utc)
        VALUES (1,900021,'ssh-ed25519','one','one',FALSE,now()),(2,900022,'ssh-ed25519','two','two',FALSE,now());
    "#).execute(db).await.unwrap();
    let captain: Uuid = sqlx::query_scalar(
        r#"UPDATE "AspNetUsers" SET role=$1,security_stamp='ssh-test'
        WHERE id=(SELECT captain_id FROM "Teams" WHERE id=900011) RETURNING id"#,
    )
    .bind(Role::User as i16)
    .fetch_one(db)
    .await
    .unwrap();
    let token = state
        .token
        .issue(captain, Role::User, "fixture-one", "ssh-test")
        .unwrap();
    let access = || validate_ssh_access(&state, 1, 900021, 900031, "one");
    let proof = |flag: &str| Some(json!({"sshChallengeId":900031, "flags":[flag]}));
    let initial = request(&app, &token, None).await;
    let old = initial["services"][0]["currentFlag"].as_str().unwrap();
    assert_eq!(initial["services"][0]["sshRequiresFlag"], true);
    assert_eq!(
        initial["services"][0].get("sshProofExpiresAtRound"),
        Some(&Value::Null)
    );
    // The fixture's only earlier scoring submission was already expired.
    assert_eq!(initial["services"][0]["sshProofExpired"], true);
    assert_eq!(initial["services"][0]["allowOwnFlagForSshUnlock"], false);
    let denied = request(&app, &token, proof(old)).await;
    assert_eq!(denied["results"][0]["status"], "self_attack");
    sqlx::query(
        r#"UPDATE "GameChallenges" SET ad_allow_own_flag_for_ssh_unlock=TRUE WHERE id=900031"#,
    )
    .execute(db)
    .await
    .unwrap();
    let hidden = request(&app, &token, None).await;
    assert_eq!(hidden["services"][0]["allowOwnFlagForSshUnlock"], true);
    assert!(hidden["services"][0]["currentFlag"].is_null());
    let denied = request(&app, &token, proof(old)).await;
    assert_eq!(denied["results"][0]["status"], "self_attack");
    assert!(access().await.is_err());

    let recent = advance(db, 9).await;
    let ordinary = request(&app, &token, Some(json!({"flags":[recent]}))).await;
    assert_eq!(ordinary["results"][0]["status"], "self_attack");
    let other = request(
        &app,
        &token,
        Some(json!({"sshChallengeId":900032, "flags":[recent]})),
    )
    .await;
    assert_eq!(other["results"][0]["status"], "wrong");
    assert!(access().await.is_err());
    let newer = advance(db, 10).await;
    for (flag, expiry) in [(&recent, 11), (&newer, 12), (&recent, 12), (&newer, 12)] {
        let response = request(&app, &token, proof(flag)).await;
        assert_eq!(response["acceptedCount"], 0);
        assert_eq!(response["results"][0]["status"], "ssh_proof");
        let view = request(&app, &token, None).await;
        assert!(view["services"][0]["currentFlag"].is_null());
        assert_eq!(view["services"][0]["sshProofExpiresAtRound"], expiry);
        assert_eq!(view["services"][0]["sshProofExpired"], false);
        assert!(access().await.is_ok());
    }
    assert!(validate_ssh_access(&state, 1, 900021, 900032, "one")
        .await
        .is_err());
    assert!(validate_ssh_access(&state, 2, 900022, 900031, "two")
        .await
        .is_err());
    assert!(validate_ssh_access(&state, 1, 900021, 900031, "wrong")
        .await
        .is_err());
    let counts: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT
        (SELECT count(*) FROM "AdSshOwnFlagProofs"),
        (SELECT count(*) FROM "AdAttacks"),
        (SELECT count(*) FROM "AdPatchUnlocks")"#,
    )
    .fetch_one(db)
    .await
    .unwrap();
    // The scoring fixture starts with one accepted opponent capture from round 1.
    assert_eq!(counts, (1, 1, 0));
    advance(db, 11).await;
    assert!(access().await.is_ok());
    let current = advance(db, 12).await;
    let expired = request(&app, &token, proof(&newer)).await;
    assert_eq!(expired["results"][0]["status"], "expired");
    let locked = request(&app, &token, None).await;
    assert_eq!(
        locked["services"][0].get("sshProofExpiresAtRound"),
        Some(&Value::Null)
    );
    assert_eq!(locked["services"][0]["sshProofExpired"], true);
    assert!(access().await.is_err());
    assert_eq!(
        request(&app, &token, proof(&current)).await["results"][0]["status"],
        "ssh_proof"
    );
    assert!(access().await.is_ok());
    sqlx::query(
        r#"UPDATE "GameChallenges" SET ad_allow_own_flag_for_ssh_unlock=FALSE WHERE id=900031"#,
    )
    .execute(db)
    .await
    .unwrap();
    assert!(access().await.is_err());
    sqlx::query(
        r#"UPDATE "GameChallenges" SET ad_allow_own_flag_for_ssh_unlock=TRUE WHERE id=900031"#,
    )
    .execute(db)
    .await
    .unwrap();
    assert!(access().await.is_err());
    let opponent: String = sqlx::query_scalar(r#"INSERT INTO "AdFlags"
        (round_id,team_service_id,flag,planted_at,checker_qualified,service_weight)
        SELECT id,900042,$1,clock_timestamp(),TRUE,1.0 FROM "AdRounds" WHERE number=12 RETURNING flag"#)
        .bind(format!("flag{{{:032}}}", 212)).fetch_one(db).await.unwrap();
    let capture = request(&app, &token, proof(&opponent)).await;
    assert_eq!(capture["acceptedCount"], 1);
    assert_eq!(capture["results"][0]["status"], "accepted");
    assert!(access().await.is_ok());
    let renewed = request(&app, &token, None).await;
    assert_eq!(renewed["services"][0]["sshProofExpiresAtRound"], 14);
    assert_eq!(renewed["services"][0]["sshProofExpired"], false);
    drop(app);
    drop(state);
    fixture.cleanup().await;
}
