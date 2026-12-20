use super::*;
use serde_json::{json, Value};

mod finals;

async fn body(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap()
}

async fn prepare(pool: &PgPool) {
    sqlx::raw_sql(r#"CREATE TABLE "GameManagers"(id serial PRIMARY KEY,game_id int,user_id uuid);
        CREATE TABLE "AdRounds"(game_id int,number int,start_time_utc timestamptz,end_time_utc timestamptz,finalized boolean);
        INSERT INTO "Games"(id,deletion_pending,practice_mode,start_time_utc,end_time_utc)
          VALUES(2,false,true,now()-interval '1 hour',now()+interval '1 hour');
    "#).execute(pool).await.unwrap();
    for _ in 0..2 {
        sqlx::raw_sql(crate::migrations::m0377_ad_patch_activity::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
        sqlx::raw_sql(crate::migrations::m0398_ad_patch_team_delay::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
        sqlx::raw_sql(crate::migrations::m0399_ad_zip_activity_defaults::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
        sqlx::raw_sql(crate::migrations::m0400_ad_published_zips::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
        sqlx::raw_sql(crate::migrations::m0401_ad_automatic_zip_sharing::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
        sqlx::raw_sql(crate::migrations::m0405_ad_zip_sharing::UP_SQL)
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn other_team(pool: &PgPool, user: &CurrentUser) -> CurrentUser {
    let viewer = CurrentUser {
        id: Uuid::new_v4(),
        ..user.clone()
    };
    for sql in [
        r#"INSERT INTO "Teams"(id,captain_id,name) VALUES(5,$1,'Finches')"#,
        r#"INSERT INTO "AspNetUsers" VALUES ($1,1,true,'stamp')"#,
        r#"INSERT INTO "UserParticipations" VALUES ($1,1,5,6)"#,
        r#"INSERT INTO "IdentityObservations" VALUES ($1,1,5,6,now())"#,
    ] {
        sqlx::query(sql)
            .bind(viewer.id)
            .execute(pool)
            .await
            .unwrap();
    }
    viewer
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finalized_rounds_release_automatic_zips_without_team_permission() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let player = super::super::super::web_router().with_state(state);
    let pool = &db.pool;
    prepare(pool).await;
    sqlx::raw_sql(r#"ALTER TABLE "Teams" ADD COLUMN name TEXT NOT NULL DEFAULT 'Owls';
        ALTER TABLE "GameChallenges" ADD COLUMN title TEXT NOT NULL DEFAULT 'Field Notes';
        UPDATE "AdPatchStarters" SET starter_download_after_unlock=true WHERE challenge_id=10;
        INSERT INTO "AdPatchActivityPolicies"(game_id,enabled,revision,team_delay_ticks,changed_at)
          VALUES(1,true,1,10,now()-interval '1 hour');
        INSERT INTO "AdTeamServices"(id,game_id,participation_id,challenge_id) VALUES(24,1,6,10);
        INSERT INTO "AdPatchUnlocks" VALUES(24);
        INSERT INTO "AdRounds" SELECT 1,n,now()-make_interval(mins=>31-n),now()-make_interval(mins=>30-n),n<>11
          FROM generate_series(1,11) n"#).execute(pool).await.unwrap();
    let viewer = other_team(pool, &user).await;
    let saved = body(history::save(&player, &user, 0, &zip(true)).await).await;
    sqlx::query(r#"INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result,input)
        SELECT gen_random_uuid(),gen_random_uuid()::text,gen_random_uuid(),repeat('a',64),1,10,k,s,
          now()-interval '31 minutes',now()-interval '29 minutes 30 seconds','{"reset":true}',
          '{"serviceId":20,"participationId":3,"playerPolicy":true,"candidateRevision":1}'::jsonb ||
          CASE WHEN delay IS NULL THEN '{}'::jsonb ELSE jsonb_build_object('publishAfterTicks',delay,'publishCommit',$1::text) END
        FROM (VALUES ('AdActivate',2,10),('AdActivate',2,NULL),('AdActivate',3,10),('AdRollback',2,10)) v(k,s,delay)"#)
        .bind(saved["commitId"].as_str().unwrap()).execute(pool).await.unwrap();
    sqlx::query(r#"DELETE FROM "ControlPlaneJobs""#)
        .execute(pool)
        .await
        .unwrap();
    let ids = sqlx::query_scalar::<_, Uuid>(r#"SELECT id FROM "AdPublishedPatchZips" ORDER BY id"#)
        .fetch_all(pool)
        .await
        .unwrap();
    assert_eq!(ids.len(), 2);
    let path = format!("patch-activity/{}/source.zip", ids[0]);
    let download = |actor| request(&player, "GET", 10, &path, actor, Body::empty());
    let feed = || {
        request(
            &player,
            "GET",
            10,
            "patch-activity?teams=true",
            Some(&viewer),
            Body::empty(),
        )
    };
    assert_eq!(body(feed().await).await["items"], json!([]));
    let search = async |term: &str| {
        let path = format!("patch-activity?teams=true&zipOnly=true&search={term}");
        body(request(&player, "GET", 10, &path, Some(&viewer), Body::empty()).await).await
    };
    assert_eq!(search("owls").await["items"], json!([]));
    assert_eq!(
        download(Some(&viewer)).await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=true WHERE number=11"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        body(feed().await).await["items"],
        json!([{"teamName":"Owls","tick":1,"deployments":2,"zips":ids}])
    );
    for term in ["wLs", "1", "%20OWLS%20"] {
        assert_eq!(search(term).await["items"][0]["zips"], json!(ids));
    }
    for term in ["Finches", "%25", "_", "11"] {
        assert_eq!(search(term).await["items"], json!([]));
    }
    let response = download(Some(&viewer)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/zip");
    let bytes = to_bytes(response.into_body(), 8192).await.unwrap();
    assert_eq!(
        PatchManifest::from_zip(&bytes).unwrap().tree_id(),
        saved["treeId"]
    );
    assert_eq!(download(None).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(download(Some(&user)).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(body(feed().await).await["shareDeployedZips"], true);
    sqlx::raw_sql(r#"UPDATE "AdPatchStarters" SET share_deployed_zips=false WHERE challenge_id=10;
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result,input)
        VALUES(gen_random_uuid(),'private',gen_random_uuid(),repeat('a',64),1,10,'AdActivate',2,
          now()-interval '31 minutes',now()-interval '29 minutes 30 seconds','{"reset":true}',
          '{"serviceId":20,"participationId":3,"playerPolicy":true,"candidateRevision":1}')"#)
        .execute(pool).await.unwrap();
    let private = body(feed().await).await;
    assert_eq!(private["shareDeployedZips"], false);
    assert_eq!(
        private["items"],
        json!([{"teamName":"Owls","tick":1,"deployments":3}])
    );
    assert_eq!(search("owls").await["items"], json!([]));
    assert_eq!(
        download(Some(&viewer)).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &player,
            "GET",
            10,
            "patch-starter",
            Some(&viewer),
            Body::empty()
        )
        .await
        .status(),
        StatusCode::OK
    );
    sqlx::query(r#"UPDATE "AdPatchStarters" SET share_deployed_zips=true WHERE challenge_id=10"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(search("owls").await["items"][0]["zips"], json!(ids));
    assert_ne!(
        request(&player, "GET", 12, &path, Some(&viewer), Body::empty())
            .await
            .status(),
        StatusCode::OK
    );
    for change in [
        r#"UPDATE "Participations" SET division_id=NULL WHERE id=3"#,
        r#"UPDATE "Participations" SET division_id=7,status=0 WHERE id=3"#,
        r#"UPDATE "Participations" SET status=1 WHERE id=3; UPDATE "AdPatchStarters" SET starter_download_after_unlock=false"#,
        r#"UPDATE "AdPatchStarters" SET starter_download_after_unlock=true; DELETE FROM "AdPatchUnlocks" WHERE service_id=24"#,
        r#"INSERT INTO "AdPatchUnlocks" VALUES(24); UPDATE "AdPatchActivityPolicies" SET enabled=false"#,
        r#"UPDATE "AdPatchActivityPolicies" SET enabled=true; UPDATE "GameChallenges" SET is_enabled=false WHERE id=10"#,
        r#"UPDATE "GameChallenges" SET is_enabled=true WHERE id=10; UPDATE "Games" SET end_time_utc=now()-interval '1 second' WHERE id=1"#,
    ] {
        sqlx::raw_sql(change).execute(pool).await.unwrap();
        let status = download(Some(&viewer)).await.status();
        assert!(
            matches!(status, StatusCode::NOT_FOUND | StatusCode::FORBIDDEN),
            "{change} returned {status}"
        );
    }
    db.close().await;
}

pub(super) async fn check(pool: &PgPool, player: &Router, editor: &Router, user: &CurrentUser) {
    prepare(pool).await;
    let activity = |challenge, actor| {
        request(
            player,
            "GET",
            challenge,
            "patch-activity",
            actor,
            Body::empty(),
        )
    };
    assert_eq!(activity(10, None).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body(activity(10, Some(user)).await).await, Value::Null);
    let admin = CurrentUser {
        role: crate::utils::enums::Role::Admin,
        ..user.clone()
    };
    let set = |actor: &CurrentUser, enabled, revision| {
        let mut req = Request::put("/api/edit/games/1/ad/patch-activity")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"enabled":enabled,"expectedRevision":revision}).to_string(),
            ))
            .unwrap();
        signed_in(&mut req, actor);
        editor.clone().oneshot(req)
    };
    assert_eq!(
        set(user, true, 0).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        set(&admin, true, 0).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()+interval '1 hour' WHERE id=1"#)
        .execute(pool)
        .await
        .unwrap();
    let enabled = json!({"enabled":true,"revision":1,"editable":true});
    assert_eq!(body(set(&admin, true, 0).await.unwrap()).await, enabled);
    assert_eq!(body(set(&admin, true, 0).await.unwrap()).await, enabled);
    assert_eq!(
        set(&admin, false, 0).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_ne!(activity(10, Some(user)).await.status(), StatusCode::OK);
    sqlx::raw_sql(r#"UPDATE "Games" SET start_time_utc=now()-interval '25 minutes' WHERE id=1;
        UPDATE "AdPatchActivityPolicies" SET changed_at=now()-interval '30 minutes';
        INSERT INTO "AdRounds" VALUES
          (1,1,now()-interval '20 minutes',now()-interval '19 minutes',true),
          (1,2,now()-interval '19 minutes',now()-interval '18 minutes',false);
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result)
        SELECT gen_random_uuid(),gen_random_uuid()::text,gen_random_uuid(),repeat('a',64),g,c,k,s,
          now()-make_interval(mins=>age),CASE WHEN s IN (2,3) THEN now()-interval '19 minutes 30 seconds' END,'{"reset":true}'::jsonb
        FROM (VALUES (1,10,'AdActivate',2,20),(2,10,'AdActivate',2,20),(1,12,'AdActivate',2,20),
          (1,10,'AdActivate',3,20),(1,10,'AdActivate',1,20),(1,10,'AdReset',2,20),(1,10,'AdActivate',2,35)) v(g,c,k,s,age);
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result)
        SELECT gen_random_uuid(),gen_random_uuid()::text,gen_random_uuid(),repeat('a',64),1,10,'AdActivate',2,now()-interval '20 minutes',now()-interval '19 minutes 30 seconds',receipt
        FROM (VALUES ('{"reset":false,"alreadyReplaced":true}'::jsonb),
                     ('{"reset":true,"alreadyReplaced":true}'::jsonb), (NULL::jsonb)) AS retries(receipt);
    "#).execute(pool).await.unwrap();
    assert_eq!(body(activity(10, Some(user)).await).await, json!([]));
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=true WHERE number=2"#)
        .execute(pool)
        .await
        .unwrap();
    let report = activity(10, Some(user)).await;
    assert_eq!(report.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(body(report).await, json!([{"round":1,"deployments":2}]));
    assert_eq!(
        body(
            request(
                player,
                "GET",
                10,
                "patch-activity?teams=true",
                Some(user),
                Body::empty()
            )
            .await
        )
        .await,
        json!([{"round":1,"deployments":2}])
    );
    assert_ne!(activity(11, Some(user)).await.status(), StatusCode::OK);
    assert_ne!(activity(12, Some(user)).await.status(), StatusCode::OK);
    assert_eq!(
        set(&admin, false, 1).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    check_archive(pool, player, user).await;
}

pub(super) async fn check_defaults(pool: &PgPool, editor: &Router, user: &CurrentUser) {
    prepare(pool).await;
    let admin = CurrentUser {
        role: crate::utils::enums::Role::Admin,
        ..user.clone()
    };
    let read = |actor: &CurrentUser| {
        let mut req = Request::get("/api/edit/games/1/ad/patch-activity")
            .body(Body::empty())
            .unwrap();
        signed_in(&mut req, actor);
        editor.clone().oneshot(req)
    };
    let enable = |actor: &CurrentUser, ticks| {
        let mut req = Request::put("/api/edit/games/1/ad/patch-activity")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"enabled":true,"enableLive":true,
                "teamDelayTicks":ticks,"expectedRevision":0})
                .to_string(),
            ))
            .unwrap();
        signed_in(&mut req, actor);
        editor.clone().oneshot(req)
    };
    sqlx::query(r#"INSERT INTO "GameManagers"(game_id,user_id) VALUES(1,$1)"#)
        .bind(user.id)
        .execute(pool)
        .await
        .unwrap();
    let before = body(read(&admin).await.unwrap()).await;
    assert_eq!(
        before,
        json!({"enabled":false,"revision":0,"editable":false,"canEnableLive":true})
    );
    assert_eq!(
        enable(user, 10).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        enable(&admin, 1).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=false WHERE challenge_id<>11"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        enable(&admin, 10).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=true WHERE challenge_id=10"#)
        .execute(pool)
        .await
        .unwrap();
    let live = json!({"enabled":true,"revision":1,"editable":false,"teamDelayTicks":10});
    assert_eq!(body(enable(&admin, 10).await.unwrap()).await, live);
    assert_eq!(body(enable(&admin, 10).await.unwrap()).await, live);
    assert!(sqlx::query_scalar::<_, bool>(
        r#"SELECT live_only FROM "AdPatchActivityPolicies" WHERE game_id=1"#
    )
    .fetch_one(pool)
    .await
    .unwrap());
    sqlx::raw_sql(r#"
      UPDATE "Games" SET start_time_utc=now()+interval '1 hour' WHERE id=2;
      INSERT INTO "GameChallenges"(id,game_id,"Type",ad_self_hosted) VALUES
        (25,2,4,true),(26,2,4,false),(27,2,1,false);
      INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive,zip_patch_enabled)
        SELECT n,tree_id,archive,n<>26 FROM "AdPatchStarters",generate_series(25,27) n WHERE challenge_id=10;
    "#).execute(pool).await.unwrap();
    let saved = || {
        sqlx::query_as::<_, (bool, Option<i32>)>(
            r#"SELECT enabled,team_delay_ticks FROM "AdPatchActivityPolicies" WHERE game_id=2"#,
        )
        .fetch_optional(pool)
    };
    assert_eq!(saved().await.unwrap(), None);
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=true WHERE challenge_id=26"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(saved().await.unwrap(), Some((true, Some(10))));
    sqlx::raw_sql(
        r#"UPDATE "AdPatchActivityPolicies" SET enabled=false,team_delay_ticks=NULL WHERE game_id=2;
      UPDATE "AdPatchStarters" SET zip_patch_enabled=true WHERE challenge_id=26;"#,
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::raw_sql(crate::migrations::m0399_ad_zip_activity_defaults::UP_SQL)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(saved().await.unwrap(), Some((false, None)));
}

pub(super) async fn check_named(
    pool: &PgPool,
    player: &Router,
    editor: &Router,
    user: &CurrentUser,
) {
    prepare(pool).await;
    let admin = CurrentUser {
        role: crate::utils::enums::Role::Admin,
        ..user.clone()
    };
    let set = |ticks, revision| {
        let mut req = Request::put("/api/edit/games/1/ad/patch-activity")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"enabled":true,"teamDelayTicks":ticks,"expectedRevision":revision})
                    .to_string(),
            ))
            .unwrap();
        signed_in(&mut req, &admin);
        editor.clone().oneshot(req)
    };
    let view = || {
        request(
            player,
            "GET",
            10,
            "patch-activity?teams=true",
            Some(user),
            Body::empty(),
        )
    };
    assert_eq!(body(view().await).await, Value::Null);
    sqlx::raw_sql(
        r#"UPDATE "Games" SET start_time_utc=now()+interval '10 minutes' WHERE id=1;
        ALTER TABLE "Teams" ADD COLUMN name TEXT NOT NULL DEFAULT 'Owls';
        ALTER TABLE "GameChallenges" ADD COLUMN title TEXT NOT NULL DEFAULT 'Field Notes';
        INSERT INTO "Teams"(id,name) VALUES(5,'Finches');
        INSERT INTO "AdTeamServices"(id,game_id,participation_id,challenge_id) VALUES(24,1,6,10)"#,
    )
    .execute(pool)
    .await
    .unwrap();
    for ticks in [-1, 0, 10001] {
        assert_eq!(
            set(ticks, 0).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(body(set(1, 0).await.unwrap()).await["teamDelayTicks"], 1);
    let policy = json!({"enabled":true,"teamDelayTicks":2,"revision":2,"editable":true});
    assert_eq!(body(set(2, 1).await.unwrap()).await, policy);
    assert_eq!(body(set(2, 1).await.unwrap()).await, policy);
    assert_eq!(set(3, 1).await.unwrap().status(), StatusCode::CONFLICT);
    let mut get = Request::get("/api/edit/games/1/ad/patch-activity")
        .body(Body::empty())
        .unwrap();
    signed_in(&mut get, &admin);
    assert_eq!(
        body(editor.clone().oneshot(get).await.unwrap()).await,
        policy
    );
    assert_ne!(view().await.status(), StatusCode::OK);
    sqlx::raw_sql(r#"UPDATE "Games" SET start_time_utc=now()-interval '45 minutes' WHERE id=1;
        UPDATE "AdPatchActivityPolicies" SET changed_at=now()-interval '46 minutes';
        INSERT INTO "AdRounds" VALUES
          (1,1,now()-interval '30 minutes',now()-interval '29 minutes',true),
          (1,2,now()-interval '29 minutes',now()-interval '28 minutes',true),
          (1,4,now()-interval '27 minutes',now()-interval '26 minutes',false),
          (1,5,now()-interval '1 minute',now()+interval '1 minute',true);
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result,input)
        SELECT gen_random_uuid(),gen_random_uuid()::text,gen_random_uuid(),repeat('a',64),1,10,k,s,
          now()-interval '31 minutes',now()-interval '29 minutes 30 seconds',jsonb_build_object('reset',ok),
          jsonb_build_object('serviceId',service,'participationId',part)
        FROM (VALUES ('AdActivate',2,true,24,6),('AdActivate',2,true,24,6),('AdActivate',2,true,20,3),
          ('AdActivate',2,true,20,6),('AdActivate',3,true,24,6),('AdReset',2,true,24,6),
          ('AdRollback',2,true,24,6),('AdActivate',2,false,24,6)) v(k,s,ok,service,part)"#).execute(pool).await.unwrap();
    assert_eq!(set(1, 2).await.unwrap().status(), StatusCode::CONFLICT);
    let empty = json!({"challenge":"Field Notes","shareDeployedZips":false,"delayTicks":2,"items":[],"next":null});
    assert_eq!(body(view().await).await, empty);
    let invalid = request(
        player,
        "GET",
        10,
        "patch-activity?teams=true&afterTick=1",
        Some(user),
        Body::empty(),
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body(
            request(
                player,
                "GET",
                10,
                "patch-activity",
                Some(user),
                Body::empty()
            )
            .await
        )
        .await,
        json!([])
    );
    // Replaying completion and expiring the job must not duplicate or erase
    // a deferred deployment. Include a real running-to-succeeded transition.
    sqlx::raw_sql(r#"
        UPDATE "ControlPlaneJobs" SET status=2 WHERE status=2;
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,input)
        VALUES(gen_random_uuid(),'pending',gen_random_uuid(),repeat('b',64),1,10,'AdActivate',1,
          now()-interval '31 minutes','{"serviceId":24,"participationId":6}');
        UPDATE "ControlPlaneJobs" SET status=2,finished_at_utc=now()-interval '29 minutes 30 seconds',
          result='{"reset":true}' WHERE scope_key='pending';
        DELETE FROM "ControlPlaneJobs";
        UPDATE "AdRounds" SET finalized=true WHERE number=4"#)
        .execute(pool)
        .await
        .unwrap();
    let response = view().await;
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    assert_eq!(
        body(response).await,
        json!({"challenge":"Field Notes","shareDeployedZips":false,"delayTicks":2,
        "items":[{"teamName":"Finches","tick":1,"deployments":3}],"next":null})
    );
    for change in [
        r#"UPDATE "Participations" SET division_id=NULL WHERE id=6"#,
        r#"UPDATE "Participations" SET division_id=7,status=0 WHERE id=6"#,
    ] {
        sqlx::query(change).execute(pool).await.unwrap();
        assert_eq!(body(view().await).await, empty);
    }
    sqlx::raw_sql(r#"UPDATE "Participations" SET status=1 WHERE id=6;
        INSERT INTO "Teams"(id,name) SELECT n,'Team '||n FROM generate_series(101,120) n;
        INSERT INTO "Participations"(id,game_id,team_id,status,division_id) SELECT n,1,n,1,7 FROM generate_series(101,120) n;
        INSERT INTO "AdTeamServices"(id,game_id,participation_id,challenge_id) SELECT n,1,n,10 FROM generate_series(101,120) n;
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,kind,status,created_at_utc,finished_at_utc,result,input)
        SELECT gen_random_uuid(),n::text,gen_random_uuid(),repeat('a',64),1,10,'AdActivate',2,now()-interval '31 minutes',
          now()-interval '29 minutes 30 seconds','{"reset":true}',jsonb_build_object('serviceId',n,'participationId',n)
        FROM generate_series(101,120) n"#).execute(pool).await.unwrap();
    let first = body(view().await).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 20);
    assert_eq!(first["next"], json!({"afterTick":1,"afterTeam":119}));
    let end = body(
        request(
            player,
            "GET",
            10,
            "patch-activity?teams=true&afterTick=1&afterTeam=119",
            Some(user),
            Body::empty(),
        )
        .await,
    )
    .await;
    assert_eq!(
        end["items"],
        json!([{"teamName":"Team 120","tick":1,"deployments":1}])
    );
    assert_eq!(end["next"], Value::Null);
    sqlx::query(r#"DELETE FROM "AdPatchUnlocks" WHERE service_id=20"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(view().await.status(), StatusCode::FORBIDDEN);
}

async fn check_archive(pool: &PgPool, player: &Router, user: &CurrentUser) {
    let archive = |challenge, actor| {
        request(
            player,
            "GET",
            challenge,
            "patch-archive",
            actor,
            Body::empty(),
        )
    };
    sqlx::raw_sql(r#"ALTER TABLE "Teams" ADD COLUMN name TEXT NOT NULL DEFAULT 'Owls';
        UPDATE "AdPatchStarters" SET ssh_sources='[{"sourcePath":"Dockerfile","containerPath":"/app/Dockerfile","shareLineRangesAfterClose":true}]' WHERE challenge_id=10"#)
        .execute(pool).await.unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, content) in [
        ("Dockerfile", "FROM scratch\n# private code"),
        ("private-name.txt", "private payload"),
        (
            ".rsctf-ssh.json",
            r#"[{"sourcePath":"private-name.txt","containerPath":"/private","shareAfterClose":true}]"#,
        ),
    ] {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    let mut req = Request::post("/api/game/1/ad/challenges/10/patch-revisions")
        .header(header::CONTENT_TYPE, "application/zip")
        .header("x-rsctf-expected-revision", "0")
        .header("x-rsctf-expected-service", "20")
        .body(Body::from(zip.finish().unwrap().into_inner()))
        .unwrap();
    signed_in(&mut req, user);
    assert!(player
        .clone()
        .oneshot(req)
        .await
        .unwrap()
        .status()
        .is_success());
    let changes = serde_json::json!([{"path":"Dockerfile","kind":"Modified","hunks":[
        {"oldStart":1,"oldCount":0,"newStart":2,"newCount":1}
    ]}]);
    assert_eq!(sqlx::query_as::<_,(Value,bool)>(r#"SELECT changes,published FROM "AdSharedPatchChanges" WHERE service_id=20 AND revision=1"#)
        .fetch_one(pool).await.unwrap(), (changes.clone(),false));
    assert_eq!(
        archive(10, Some(user)).await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query(r#"UPDATE "Games" SET end_time_utc=now()-interval '1 minute'"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        archive(10, Some(user)).await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query(r#"UPDATE "Games" SET practice_mode=false"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        body(archive(10, Some(user)).await).await,
        json!({"revisions":[],"hasMore":false})
    );
    sqlx::query(r#"UPDATE "AdSharedPatchChanges" SET published=true WHERE service_id=20"#)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=false WHERE number=2"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        archive(10, Some(user)).await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=true WHERE number=2"#)
        .execute(pool)
        .await
        .unwrap();
    let res = archive(10, Some(user)).await;
    assert_eq!(res.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(
        body(res).await,
        json!({"revisions":[{"teamId":2,"teamName":"Owls","revision":1,"changes":changes}],"hasMore":false})
    );
    assert_eq!(archive(10, None).await.status(), StatusCode::UNAUTHORIZED);
    assert_ne!(archive(11, Some(user)).await.status(), StatusCode::OK);
    assert_eq!(
        body(
            request(
                player,
                "GET",
                10,
                "patch-archive?afterTeam=2&afterRevision=1",
                Some(user),
                Body::empty()
            )
            .await
        )
        .await,
        json!({"revisions":[],"hasMore":false})
    );
    // A different team's published receipts enter its division's archive only
    // while the team is accepted. List pages use the last public team/revision.
    sqlx::raw_sql(r#"INSERT INTO "Teams"(id,name) VALUES(5,'Finches');
        INSERT INTO "AdTeamServices" VALUES(24,1,6,10);
        INSERT INTO "AdPatchSourceTrees" SELECT 24,tree_id,manifest FROM "AdPatchSourceTrees" WHERE service_id=20;
        INSERT INTO "AdPatchRevisions" SELECT 24,n,tree_id,parent_id,commit_id,actor_id,created_at
            FROM "AdPatchRevisions",generate_series(1,22) n WHERE service_id=20;
        INSERT INTO "AdSharedPatchChanges" SELECT 24,n,changes,true FROM "AdSharedPatchChanges",generate_series(1,22) n WHERE service_id=20;
        UPDATE "Participations" SET division_id=NULL WHERE id=6"#)
        .execute(pool).await.unwrap();
    assert_eq!(
        body(archive(10, Some(user)).await).await["revisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    sqlx::query(r#"UPDATE "Participations" SET division_id=7,status=0 WHERE id=6"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        body(archive(10, Some(user)).await).await["revisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    sqlx::query(r#"UPDATE "Participations" SET status=1 WHERE id=6"#)
        .execute(pool)
        .await
        .unwrap();
    let page = body(archive(10, Some(user)).await).await;
    assert_eq!(page["hasMore"], true);
    assert_eq!(page["revisions"].as_array().unwrap().len(), 20);
    assert_eq!(page["revisions"][19]["revision"], 19);
    let next = body(
        request(
            player,
            "GET",
            10,
            "patch-archive?afterTeam=5&afterRevision=19",
            Some(user),
            Body::empty(),
        )
        .await,
    )
    .await;
    assert_eq!(next["hasMore"], false);
    assert_eq!(next["revisions"].as_array().unwrap().len(), 3);
    assert_eq!(next["revisions"][0]["revision"], 20);
    sqlx::query(r#"UPDATE "AdPatchActivityPolicies" SET enabled=false"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        archive(10, Some(user)).await.status(),
        StatusCode::NOT_FOUND
    );
}
