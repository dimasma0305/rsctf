//! One event, two accepted teams and distinct synthetic revisions. Mirror the
//! finals starter policies without requiring the private challenge repository.
use super::*;

const FINALS: [(i32, i32, &str); 3] = [
    (10, 20, "Field Notes"),
    (11, 21, "Relay Vault v3"),
    (12, 26, "Settlement Committee"),
];

async fn initialize(pool: &PgPool) {
    prepare(pool).await;
    sqlx::raw_sql(r#"
      ALTER TABLE "Teams" ADD COLUMN name TEXT NOT NULL DEFAULT 'Owls';
      ALTER TABLE "GameChallenges" ADD COLUMN title TEXT NOT NULL DEFAULT '';
      UPDATE "GameChallenges" SET ad_self_hosted=false WHERE id=11;
      UPDATE "AdPatchStarters" SET allow_starter_download=true WHERE challenge_id IN (10,11);
      UPDATE "AdPatchStarters" SET starter_download_after_unlock=true,share_deployed_zips=false WHERE challenge_id=12;
      INSERT INTO "AdTeamServices" VALUES (24,1,6,10),(25,1,6,11),(26,1,3,12);
      DELETE FROM "AdPatchUnlocks" WHERE service_id=22;
      INSERT INTO "AdPatchUnlocks" VALUES(26);
      INSERT INTO "AdPatchActivityPolicies"(game_id,enabled,revision,team_delay_ticks,changed_at)
        VALUES(1,true,1,10,now()-interval '1 hour');
      INSERT INTO "AdRounds" SELECT 1,48+n,now()-make_interval(mins=>31-n),now()-make_interval(mins=>30-n),n<>11
        FROM generate_series(1,11) n;
    "#).execute(pool).await.unwrap();
}

async fn record_deployments(pool: &PgPool, player: &Router, user: &CurrentUser) {
    for (challenge, service, title) in FINALS {
        sqlx::query(r#"UPDATE "GameChallenges" SET title=$2 WHERE id=$1"#)
            .bind(challenge)
            .bind(title)
            .execute(pool)
            .await
            .unwrap();
        let candidate = zip_with_version(Some(title));
        let saved = body(
            history::save_for_challenge(player, user, challenge, service, 0, &candidate).await,
        )
        .await;
        assert_eq!(
            saved["treeId"],
            PatchManifest::from_zip(&candidate).unwrap().tree_id()
        );
    }
    // Exercise both publication triggers. There are three deployments, but
    // the private challenge must never have a ZIP publication to look up.
    sqlx::query(r#"INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,
      kind,status,created_at_utc,finished_at_utc,result,input)
      SELECT gen_random_uuid(),gen_random_uuid()::text,gen_random_uuid(),repeat('a',64),1,s.challenge_id,
        'AdActivate',2,r.start_time_utc-interval '1 minute',r.start_time_utc+interval '30 seconds','{"reset":true}',
        jsonb_build_object('serviceId',s.id,'participationId',s.participation_id,'playerPolicy',true,'candidateRevision',1)
      FROM "AdTeamServices" s CROSS JOIN "AdRounds" r WHERE s.id IN (20,21,26) AND r.number=49"#)
        .execute(pool).await.unwrap();
}

async fn assert_archive(response: Response, expected: &[u8]) {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    let bytes = to_bytes(response.into_body(), 8192).await.unwrap();
    assert_eq!(
        PatchManifest::from_zip(&bytes).unwrap().tree_id(),
        PatchManifest::from_zip(expected).unwrap().tree_id()
    );
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finals_private_starter_and_two_delayed_publications_share_one_event() {
    let Fixture {
        db,
        state,
        user,
        source,
    } = fixture().await;
    let player = super::super::super::super::web_router().with_state(state);
    let pool = &db.pool;
    initialize(pool).await;
    let viewer = other_team(pool, &user).await;
    record_deployments(pool, &player, &user).await;
    let get = async |challenge, path: &str| {
        request(
            &player,
            "GET",
            challenge,
            path,
            Some(&viewer),
            Body::empty(),
        )
        .await
    };
    for challenge in [10, 11] {
        assert_archive(get(challenge, "patch-starter").await, &source).await;
    }
    assert_eq!(
        get(12, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES(22),(24),(25)"#)
        .execute(pool)
        .await
        .unwrap();
    assert_archive(get(12, "patch-starter").await, &source).await;

    let publications = sqlx::query_as::<_, (i32, Uuid)>(
        r#"SELECT s.challenge_id,z.id FROM "AdPublishedPatchZips" z JOIN "AdTeamServices" s
          ON s.id=z.service_id ORDER BY s.challenge_id"#,
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        publications.iter().map(|row| row.0).collect::<Vec<_>>(),
        [10, 11]
    );
    let feed = async |challenge| body(get(challenge, "patch-activity?teams=true").await).await;
    // Round 59 has elapsed but is not finalized. Just nine ticks count.
    for (challenge, _, title) in FINALS {
        let report = feed(challenge).await;
        assert_eq!(report["challenge"], title);
        assert_eq!(report["delayTicks"], 10);
        assert_eq!(report["items"], json!([]));
    }
    for &(challenge, id) in &publications {
        assert_eq!(
            get(challenge, &format!("patch-activity/{id}/source.zip"))
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    sqlx::query(r#"UPDATE "AdRounds" SET finalized=true WHERE game_id=1 AND number=59"#)
        .execute(pool)
        .await
        .unwrap();
    let private = feed(12).await;
    assert_eq!(private["shareDeployedZips"], false);
    assert_eq!(
        private["items"],
        json!([{"teamName":"Owls","tick":49,"deployments":1}])
    );
    assert_archive(get(12, "patch-starter").await, &source).await;
    for (challenge, id) in publications {
        assert_eq!(
            feed(challenge).await["items"],
            json!([{"teamName":"Owls","tick":49,"deployments":1,"zips":[id]}])
        );
        let path = format!("patch-activity/{id}/source.zip");
        for (other, _, title) in FINALS {
            let response = get(other, &path).await;
            if other == challenge {
                assert_archive(response, &zip_with_version(Some(title))).await;
            } else {
                assert_eq!(response.status(), StatusCode::NOT_FOUND);
            }
        }
    }
    db.close().await;
}
