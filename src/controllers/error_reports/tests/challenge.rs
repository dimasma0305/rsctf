use super::*;
use serde_json::{json, Value};

async fn seed(pool: &sqlx::PgPool) -> i32 {
    // The game cache is process-wide, including across isolated test schemas.
    let game = 1_000_000 + (rand::random::<u32>() % 1_000_000_000) as i32;
    let (public_key, private_key) = crate::utils::crypto_utils::generate_game_keypair();
    sqlx::query(
        r#"INSERT INTO "Games"
        (id, title, public_key, private_key, hidden, practice_mode, summary, content,
         accept_without_review, allow_user_submissions, writeup_required,
         team_member_count_limit, container_count_limit, start_time_utc, end_time_utc,
         writeup_deadline, writeup_note, blood_bonus_value, ad_allow_snapshot_download,
         ad_scoring_paused)
        VALUES ($1, 'Example', $2, $3, TRUE, FALSE, '', '', TRUE, FALSE, FALSE, 0, 0,
            now() - interval '1 hour', now() + interval '1 hour',
            now() + interval '2 hours', '', 0, TRUE, FALSE)"#,
    )
    .bind(game)
    .bind(public_key)
    .bind(private_key)
    .execute(pool)
    .await
    .unwrap();
    sqlx::raw_sql(r#"
        INSERT INTO "Teams" (id, name, locked, invite_token, captain_id)
            SELECT 1, 'Example', FALSE, 'test', id FROM "AspNetUsers" WHERE user_name='participant';
        INSERT INTO "TeamMembers" (team_id,user_id) SELECT id,captain_id FROM "Teams";
        INSERT INTO "Participations" (id, status, token, game_id, team_id, suspicion_score)
            SELECT 1, 1, 'test', id, 1, 0 FROM "Games";
        INSERT INTO "UserParticipations" (user_id,game_id,team_id,participation_id)
            SELECT captain_id, game_id, team_id, p.id FROM "Teams" t JOIN "Participations" p ON p.team_id=t.id;
        INSERT INTO "IdentityObservations" (user_id,game_id,team_id,participation_id,kind,value_hash,
            value_hint,source,observed_at_utc)
            SELECT user_id,game_id,team_id,participation_id,'Fingerprint',decode(repeat('aa',32),'hex'),
                'example','GameJoin',clock_timestamp() FROM "UserParticipations";
        INSERT INTO "GameChallenges"
           (id,game_id,title,content,category,"Type",is_enabled,submission_limit,accepted_count,
            submission_count,review_status,build_status,enable_traffic_capture,enable_shared_container,
            original_score,min_score_rate,difficulty,score_curve,ad_allow_egress,ad_allow_self_reset,
            ad_ssh_requires_flag,ad_self_hosted,container_image,expose_port,memory_limit,cpu_count,storage_limit)
           SELECT 42,id,'Unsolved','',0,1,TRUE,0,0,0,0,2,FALSE,FALSE,500,0.25,5,0,
               FALSE,FALSE,FALSE,FALSE,'private-image',8080,64,1,32 FROM "Games";
    "#).execute(pool).await.unwrap();
    game
}

async fn body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 16384).await.unwrap()).unwrap()
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn unsolved_challenge_report_and_failed_launch_are_distinct_and_authorized() {
    let (db, state, app, admin, user) = fixture().await;
    let game = seed(state.pg()).await;
    let session = Uuid::new_v4();
    let path = format!("/api/errors/challenge/{game}/42");
    let launch = format!("/api/game/{game}/container/42");
    let mut receiver = state.error_inbox.test_receiver().unwrap();
    let draft = json!({"operationId":Uuid::new_v4(),"trying":"Download flag{private}",
                       "expected":"A file","contact":false});
    let post = |token: Option<&str>, data: Value| {
        app.clone()
            .oneshot(request("POST", &path, token, session, data))
    };
    for token in [None, Some(admin.as_str())] {
        assert!(post(token, draft.clone())
            .await
            .unwrap()
            .status()
            .is_client_error());
    }
    let mut invalid = draft.clone();
    invalid["trying"] = json!("  ");
    assert_eq!(
        post(Some(&user), invalid).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let mut reference = Value::Null;
    for _ in 0..2 {
        let response = post(Some(&user), draft.clone()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let receipt = body(response).await;
        assert_eq!(receipt["accepted"], true);
        if !reference.is_null() {
            assert_eq!(reference, receipt["reference"]);
        }
        reference = receipt["reference"].clone();
    }
    let inbox = app
        .clone()
        .oneshot(request(
            "GET",
            "/api/admin/errors",
            Some(&admin),
            session,
            Value::Null,
        ))
        .await
        .unwrap();
    let issues = body(inbox).await;
    assert_eq!(issues.as_array().unwrap().len(), 1);
    assert_eq!(issues[0]["source"], "Player");
    assert_eq!(issues[0]["code"], "ChallengeReport");
    assert_eq!(issues[0]["occurrences"], 1);
    let detail_path = format!("/api/admin/errors/{}", issues[0]["id"].as_str().unwrap());
    let detail = body(
        app.clone()
            .oneshot(request(
                "GET",
                &detail_path,
                Some(&admin),
                session,
                Value::Null,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(detail["feedback"].as_array().unwrap().len(), 1);
    assert_eq!(detail["feedback"][0]["trying"], "Download [redacted]");
    assert_eq!(detail["feedback"][0]["contactUser"], Value::Null);
    assert_eq!(
        reference,
        format!(
            "ERR-{}",
            detail["feedback"][0]["reference"].as_str().unwrap()
        )
    );
    assert_eq!(detail["occurrences"][0]["context"]["challengeId"], 42);
    assert!(receiver.try_recv().is_err());

    let response = app
        .clone()
        .oneshot(request("POST", &launch, Some(&user), session, Value::Null))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[capture::REPORTED_HEADER], "1");
    assert_eq!(
        response.headers()["x-rsctf-asset-unavailable"],
        "challenge-image"
    );
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.code, "ChallengeAssetUnavailable");
    assert_eq!(event.context.game_id, Some(game));
    assert_eq!(event.context.challenge_id, Some(42));
    let error = body(response).await;
    assert_eq!(error["reference"], format!("ERR-{}", event.id));
    assert!(!error.to_string().contains("private-image"));
    // Two more reports reach the session quota. The rejected fourth report
    // must roll back its occurrence, and replay must still work at the cap.
    for status in [
        StatusCode::OK,
        StatusCode::OK,
        StatusCode::TOO_MANY_REQUESTS,
    ] {
        let mut another = draft.clone();
        another["operationId"] = json!(Uuid::new_v4());
        another["contact"] = json!(true);
        assert_eq!(post(Some(&user), another).await.unwrap().status(), status);
    }
    let retry = body(post(Some(&user), draft.clone()).await.unwrap()).await;
    assert_eq!(retry["reference"], reference);
    let counts: (i64, i64, i64) = sqlx::query_as(
        r#"SELECT (SELECT count(*) FROM "ErrorOccurrences"),count(*),count(contact_user)
             FROM "ErrorFeedback""#,
    )
    .fetch_one(state.pg())
    .await
    .unwrap();
    assert_eq!(counts, (3, 3, 2));
    for revoke in [
        r#"UPDATE "GameChallenges" SET is_enabled=FALSE"#,
        r#"UPDATE "GameChallenges" SET is_enabled=TRUE;
           INSERT INTO "Divisions" (id,game_id,name,invite_code,default_permissions)
              SELECT 7,id,'Restricted','test',0 FROM "Games";
           UPDATE "Participations" SET division_id=7"#,
        r#"UPDATE "Participations" SET division_id=NULL,status=0"#,
        r#"UPDATE "Participations" SET status=1;
           UPDATE "Games" SET start_time_utc=now()+interval '10 minutes'"#,
        r#"UPDATE "Games" SET start_time_utc=now()-interval '2 hours',end_time_utc=now()-interval '1 hour'"#,
    ] {
        sqlx::raw_sql(revoke).execute(state.pg()).await.unwrap();
        assert!(post(Some(&user), draft.clone())
            .await
            .unwrap()
            .status()
            .is_client_error());
        let denied = app
            .clone()
            .oneshot(request("POST", &launch, Some(&user), session, Value::Null))
            .await
            .unwrap();
        assert!(denied.status().is_client_error());
        assert!(receiver.try_recv().is_err());
    }
    db.close().await;
}
