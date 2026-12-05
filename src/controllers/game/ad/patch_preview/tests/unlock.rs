use super::*;

async fn submit(router: &Router, user: &CurrentUser, flag: &str) -> StatusCode {
    request(
        router,
        "POST",
        10,
        "patch-unlock",
        Some(user),
        Body::from(serde_json::json!({ "flag": flag }).to_string()),
    )
    .await
    .status()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn zip_patch_unlock_requires_a_recent_unexposed_flag_for_own_service() {
    let Fixture {
        db,
        state,
        user,
        source,
    } = fixture().await;
    let router = super::super::super::web_router().with_state(state);
    sqlx::raw_sql(r#"
        DELETE FROM "AdPatchUnlocks";
        UPDATE "AdPatchStarters" SET starter_download_after_unlock=true,
          edit_policy='{"directory":"src","protected":{"src/locked.rs":["hash",33188],"private.out":["internal",33188]}}'
          WHERE challenge_id=10;
        ALTER TABLE "Games" ADD COLUMN ad_flag_lifetime_ticks INTEGER DEFAULT 3;
        CREATE TABLE "AdRounds" (id INTEGER PRIMARY KEY, game_id INTEGER, number INTEGER, start_time_utc TIMESTAMPTZ, finalized BOOLEAN);
        CREATE TABLE "AdFlags" (round_id INTEGER, team_service_id INTEGER, flag TEXT);
        CREATE TABLE "AdAttacks" (id INTEGER PRIMARY KEY);
        UPDATE "AdPatchStarters" SET zip_proof_after=now()-interval '4 minutes';
        INSERT INTO "AdRounds" VALUES (1,1,1,now()-interval '5 minutes',true),
          (2,1,2,now()-interval '3 minutes',true),(3,1,3,now()-interval '2 minutes',true),
          (4,1,4,now()-interval '1 minute',true),(5,1,5,now(),false);
        INSERT INTO "AdTeamServices" VALUES (24,1,6,10);
    "#).execute(&db.pool).await.unwrap();

    let flags = [
        "flag{aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa}",
        "flag{bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb}",
        "flag{cccccccccccccccccccccccccccccccc}",
        "flag{dddddddddddddddddddddddddddddddd}",
    ];
    for (round, service, flag) in [
        (4, 24, flags[0]),
        (1, 20, flags[1]),
        (2, 20, flags[2]),
        (5, 20, flags[3]),
    ] {
        sqlx::query(r#"INSERT INTO "AdFlags" VALUES ($1,$2,$3)"#)
            .bind(round)
            .bind(service)
            .bind(flag)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    // Round 4 is still within the normal lifetime but it predates enabling ZIP.
    sqlx::query(r#"UPDATE "AdRounds" SET start_time_utc=now()-interval '6 minutes' WHERE id=4"#)
        .execute(&db.pool)
        .await
        .unwrap();
    let previously_visible = "flag{eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee}";
    sqlx::query(r#"INSERT INTO "AdFlags" VALUES (4,20,$1)"#)
        .bind(previously_visible)
        .execute(&db.pool)
        .await
        .unwrap();

    let info = request(
        &router,
        "GET",
        10,
        "patch-preview",
        Some(&user),
        Body::empty(),
    )
    .await;
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&to_bytes(info.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(info["patchUnlocked"], false);
    assert_eq!(info["allowStarterDownload"], false);
    assert_eq!(info["starterDownloadAfterUnlock"], true);
    assert_eq!(
        info["patchPolicy"],
        serde_json::json!({"editableDirectory":"src","protectedFiles":["src/locked.rs"],"preserveExecutablePermissions":false})
    );
    assert_eq!(
        request(
            &router,
            "GET",
            10,
            "patch-starter",
            Some(&user),
            Body::empty()
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    for (route, body) in [
        ("patch-preview", Body::from(zip(true))),
        ("patch-revisions", Body::from(zip(true))),
        (
            "patch-revisions/1/build?service=20&commit=ignored",
            Body::empty(),
        ),
        (
            "patch-revisions/1/activate",
            Body::from(r#"{"service":20,"attempt":"00000000-0000-0000-0000-000000000000"}"#),
        ),
    ] {
        assert_eq!(
            request(&router, "POST", 10, route, Some(&user), body)
                .await
                .status(),
            StatusCode::FORBIDDEN,
            "{route}"
        );
    }
    assert_eq!(
        request(
            &router,
            "POST",
            10,
            "patch-unlock",
            None,
            Body::from(r#"{"flag":"ignored"}"#)
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    for invalid in [flags[0], flags[1], flags[2], previously_visible] {
        assert_eq!(
            submit(&router, &user, invalid).await,
            StatusCode::BAD_REQUEST
        );
    }
    let (first, retry) = tokio::join!(
        submit(&router, &user, flags[3]),
        submit(&router, &user, flags[3])
    );
    assert_eq!(
        (first, retry),
        (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT)
    );

    let info = request(
        &router,
        "GET",
        10,
        "patch-preview",
        Some(&user),
        Body::empty(),
    )
    .await;
    assert_eq!(info.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&to_bytes(info.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(info["patchUnlocked"], true);
    assert_eq!(info["allowStarterDownload"], true);
    let download = request(
        &router,
        "GET",
        10,
        "patch-starter",
        Some(&user),
        Body::empty(),
    )
    .await;
    assert_eq!(download.status(), StatusCode::OK);
    assert_eq!(
        to_bytes(download.into_body(), 8192).await.unwrap().as_ref(),
        source.as_slice()
    );

    let other = CurrentUser {
        id: Uuid::new_v4(),
        name: "other".into(),
        role: user.role,
        security_stamp: "other-stamp".into(),
    };
    for sql in [
        r#"INSERT INTO "Teams" (id,captain_id) VALUES (5,$1)"#,
        r#"INSERT INTO "AspNetUsers" VALUES ($1,1,true,'other-stamp')"#,
        r#"INSERT INTO "UserParticipations" VALUES ($1,1,5,6)"#,
        r#"INSERT INTO "IdentityObservations" VALUES ($1,1,5,6,now())"#,
    ] {
        sqlx::query(sql)
            .bind(other.id)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let other_info = request(
        &router,
        "GET",
        10,
        "patch-preview",
        Some(&other),
        Body::empty(),
    )
    .await;
    assert_eq!(other_info.status(), StatusCode::OK);
    let other_info: serde_json::Value =
        serde_json::from_slice(&to_bytes(other_info.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(other_info["zipPatchEnabled"], true);
    assert_eq!(other_info["patchUnlocked"], false);
    assert_eq!(other_info["allowStarterDownload"], false);
    for resource in ["patch-starter", "patch-starter?service=20"] {
        assert_eq!(
            request(&router, "GET", 10, resource, Some(&other), Body::empty())
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(
        request(
            &router,
            "POST",
            10,
            "patch-preview",
            Some(&other),
            Body::from(zip(true))
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    // A legacy opt-in must not defeat the conditional policy.
    sqlx::query(
        r#"UPDATE "AdPatchStarters" SET allow_starter_download=true WHERE challenge_id=10"#,
    )
    .execute(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        request(
            &router,
            "GET",
            10,
            "patch-starter",
            Some(&other),
            Body::empty()
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    let unlocked: Vec<i32> = sqlx::query_scalar(r#"SELECT service_id FROM "AdPatchUnlocks""#)
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(unlocked, [20]);
    let attacks: i64 = sqlx::query_scalar(r#"SELECT count(*) FROM "AdAttacks""#)
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(attacks, 0);
    assert_eq!(
        request(
            &router,
            "POST",
            10,
            "patch-preview",
            Some(&user),
            Body::from(zip(true))
        )
        .await
        .status(),
        StatusCode::OK
    );
    db.close().await;
}
