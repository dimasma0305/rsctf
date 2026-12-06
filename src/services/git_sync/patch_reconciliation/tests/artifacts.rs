#![cfg(test)]

use super::*;
use crate::services::ad::patches::PatchManifest;
use std::io::{Cursor, Write};

pub(super) async fn seed_live_artifacts(f: &Fixture) {
    let db = f.repo.state.pg();
    let team: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Teams" (name,locked,deletion_pending,invite_token,captain_id)
        VALUES ('fixture',false,false,'invite',$1) RETURNING id"#,
    )
    .bind(f.admin.id)
    .fetch_one(db)
    .await
    .unwrap();
    let participation: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Participations" (game_id,team_id,status,token,suspicion_score)
        VALUES ($1,$2,1,'participant',0) RETURNING id"#,
    )
    .bind(f.repo.game.id)
    .bind(team)
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "TeamMembers" (team_id,user_id) VALUES ($1,$2)"#)
        .bind(team)
        .bind(f.admin.id)
        .execute(db)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "UserParticipations" (user_id,game_id,team_id,participation_id) VALUES ($1,$2,$3,$4)"#)
        .bind(f.admin.id).bind(f.repo.game.id).bind(team).bind(participation).execute(db).await.unwrap();
    sqlx::query(r#"INSERT INTO "IdentityObservations" (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source)
        VALUES ($1,$2,$3,$4,'Fingerprint',decode(repeat('ab',32),'hex'),'fixture','GameJoin')"#)
        .bind(f.admin.id).bind(f.repo.game.id).bind(team).bind(participation).execute(db).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdTeamServices" (id,game_id,participation_id,challenge_id,host,port,status,container_id)
        VALUES (452425,$1,$2,$3,'healthy',8080,1,'unchanged-container')"#)
        .bind(f.repo.game.id).bind(participation).bind(f.challenge).execute(db).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" (service_id) VALUES (452425)"#)
        .execute(db)
        .await
        .unwrap();
    let other_team: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Teams" (name,locked,deletion_pending,invite_token,captain_id)
        VALUES ('untouched',false,false,'other-invite',$1) RETURNING id"#,
    )
    .bind(f.admin.id)
    .fetch_one(db)
    .await
    .unwrap();
    let other: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Participations" (game_id,team_id,status,token,suspicion_score)
        VALUES ($1,$2,1,'other-participant',0) RETURNING id"#,
    )
    .bind(f.repo.game.id)
    .bind(other_team)
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdTeamServices" (id,game_id,participation_id,challenge_id,host,port,status,container_id)
        VALUES (450196,$1,$2,$3,'other-healthy',8081,1,'untouched-container')"#)
        .bind(f.repo.game.id).bind(other).bind(f.challenge).execute(db).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" (service_id) VALUES (450196)"#)
        .execute(db)
        .await
        .unwrap();
    let archive: Vec<u8> =
        sqlx::query_scalar(r#"SELECT archive FROM "AdPatchStarters" WHERE challenge_id=$1"#)
            .bind(f.challenge)
            .fetch_one(db)
            .await
            .unwrap();
    let manifest = PatchManifest::from_zip(&archive).unwrap();
    let tree = manifest.tree_id();
    sqlx::query(
        r#"INSERT INTO "AdPatchSourceTrees" (service_id,tree_id,manifest) VALUES (452425,$1,$2)"#,
    )
    .bind(&tree)
    .bind(manifest.to_record().unwrap())
    .execute(db)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchRevisions" (service_id,revision,tree_id,parent_id,commit_id,actor_id,created_at)
        SELECT 452425,n,$1,$1,$1,$2,now() FROM generate_series(1,3) n"#)
        .bind(&tree).bind(f.admin.id).execute(db).await.unwrap();
    sqlx::query(
        r#"INSERT INTO "AdPatchBuilds" (service_id,revision,attempt,profile,status)
        VALUES (452425,3,$1,'docker','Ready')"#,
    )
    .bind(uuid::Uuid::new_v4())
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO "AdPatchCandidates" (service_id,revision,digest,archive_bytes)
        VALUES (452425,3,$1,1)"#,
    )
    .bind("b".repeat(64))
    .execute(db)
    .await
    .unwrap();
    let round: i32 = sqlx::query_scalar(
        r#"INSERT INTO "AdRounds" (game_id,number,start_time_utc,end_time_utc,finalized)
        VALUES ($1,1,now()-interval '1 minute',now(),true) RETURNING id"#,
    )
    .bind(f.repo.game.id)
    .fetch_one(db)
    .await
    .unwrap();
    sqlx::query(r#"INSERT INTO "AdFlags" (round_id,team_service_id,flag,planted_at) VALUES ($1,452425,'flag{aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa}',now())"#)
        .bind(round).execute(db).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdCheckResults" (round_id,team_service_id,status,checked_at,sla_credit,flag_verified)
        VALUES ($1,452425,1,now(),1.0,true)"#).bind(round).execute(db).await.unwrap();
}

fn archive(executable: bool, extra: bool, protected: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, mode, content) in [
        ("Dockerfile", 0o644, "FROM scratch\n"),
        (
            "contracts/Setup.sol",
            0o644,
            if protected { "changed" } else { "protected" },
        ),
        (
            "contracts/FeePool.sol",
            if executable { 0o755 } else { 0o644 },
            "editable",
        ),
    ] {
        zip.start_file(
            path,
            zip::write::SimpleFileOptions::default().unix_permissions(mode),
        )
        .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    if extra {
        zip.start_file(
            "contracts/new",
            zip::write::SimpleFileOptions::default().unix_permissions(0o755),
        )
        .unwrap();
        zip.write_all(b"new executable").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub(super) async fn assert_policy(f: &Fixture) {
    let router = crate::controllers::game::ad::web_router().with_state(f.repo.state.clone());
    let base = format!(
        "/api/game/{}/ad/challenges/{}/patch-preview",
        f.repo.game.id, f.challenge
    );
    let mut info = Request::builder().uri(&base).body(Body::empty()).unwrap();
    info.extensions_mut().insert(f.admin.clone());
    let response = router.clone().oneshot(info).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let info: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(info["patchPolicy"]["preserveExecutablePermissions"], true);
    for (executable, extra, protected, allowed) in [
        (false, false, false, true),
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
    ] {
        for compare in ["starter", "latest"] {
            let mut req = Request::builder()
                .method("POST")
                .uri(format!("{base}?base={compare}"))
                .header("content-type", "application/zip")
                .body(Body::from(archive(executable, extra, protected)))
                .unwrap();
            req.extensions_mut().insert(f.admin.clone());
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap())
                    .unwrap();
            assert_eq!(body["patchAllowed"], allowed, "{body}");
        }
    }
}
