use super::*;
use crate::utils::enums::Role;

fn qa_zip(slot: u8, revision: u8) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    archive.start_file("Dockerfile", options).unwrap();
    archive.write_all(b"FROM scratch\n").unwrap();
    archive.start_file("playtest-qa.txt", options).unwrap();
    writeln!(archive, "ZIP QA {slot:02} revision {revision}").unwrap();
    archive.finish().unwrap().into_inner()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn dev_qa_zip_batch_is_private_bounded_and_replay_safe() {
    let Fixture {
        db,
        state,
        mut user,
        ..
    } = fixture().await;
    sqlx::raw_sql(r#"
        ALTER TABLE "Teams" ADD COLUMN name text DEFAULT 'Playtest';
        ALTER TABLE "AspNetUsers" ADD COLUMN user_name text DEFAULT 'player', ADD COLUMN email text;
        ALTER TABLE "GameChallenges" ADD COLUMN title text DEFAULT 'Field Notes';
        UPDATE "AspNetUsers" SET role=3;
        INSERT INTO "GameChallenges"(id,game_id,"Type",ad_self_hosted) VALUES(2,1,4,false);
        INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive,allow_starter_download,zip_patch_enabled)
        SELECT 2,tree_id,archive,true,true FROM "AdPatchStarters" WHERE challenge_id=10;
        INSERT INTO "AdTeamServices"(id,game_id,participation_id,challenge_id) VALUES(25,1,3,2);
        INSERT INTO "AdPatchUnlocks" VALUES (25);
        CREATE TABLE "Logs" (time_utc timestamptz,level text,logger text,message text,user_name text,status text);
        INSERT INTO "Teams"(id,captain_id,name)
        SELECT n+2,gen_random_uuid(),'ZIP QA '||lpad(n::text,2,'0') FROM generate_series(1,10) n;
        INSERT INTO "AspNetUsers"(id,email,role)
        SELECT captain_id,'zipqa'||right(name,2)||'@rsctf.test',1 FROM "Teams" WHERE id>2;
        INSERT INTO "Participations"(id,game_id,team_id,status,division_id)
        SELECT 100+id,1,id,1,7 FROM "Teams" WHERE id>2;
        INSERT INTO "AdTeamServices"(id,game_id,participation_id,challenge_id)
        SELECT id,1,id,2 FROM "Participations" WHERE id>100;
    "#).execute(&db.pool).await.unwrap();
    let scope = playtest::Scope::parse("1:2:player:2")
        .unwrap()
        .on_fixture(db.pool.connect_options().get_database().unwrap());
    let router = playtest::scoped(super::super::super::web_router(), scope).with_state(state);
    let upload = async |actor: &CurrentUser, slot: u8, revision: u8, bytes: Vec<u8>| {
        request(
            &router,
            "POST",
            2,
            &format!("dev-qa-zips/{slot}/{revision}"),
            Some(actor),
            Body::from(bytes),
        )
        .await
        .status()
    };
    assert_eq!(
        upload(&user, 1, 1, qa_zip(1, 1)).await,
        StatusCode::FORBIDDEN
    );
    user.role = Role::Admin;
    assert_eq!(
        upload(&user, 11, 1, qa_zip(11, 1)).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        upload(&user, 1, 11, qa_zip(1, 11)).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        upload(&user, 1, 1, zip(true)).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        upload(&user, 1, 2, qa_zip(1, 2)).await,
        StatusCode::CONFLICT
    );
    for slot in 1..=10 {
        for revision in 1..=10 {
            // Exercise the same admission budget and pacing as the browser.
            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
            assert_eq!(
                upload(&user, slot, revision, qa_zip(slot, revision)).await,
                StatusCode::NO_CONTENT
            );
        }
    }
    assert_eq!(
        upload(&user, 1, 1, qa_zip(1, 1)).await,
        StatusCode::NO_CONTENT
    );
    let stats = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        r#"SELECT count(*),count(DISTINCT tree_id),
        (SELECT count(*) FROM "Logs" WHERE logger='DevQaZip'),
        (SELECT count(*) FROM "AdPatchUnlocks" WHERE service_id>100) FROM "AdPatchRevisions""#,
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(stats, (100, 100, 100, 0));
    db.close().await;
}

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
