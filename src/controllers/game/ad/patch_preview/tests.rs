use super::*;
use axum::{
    body::{to_bytes, Body},
    http::StatusCode,
    Router,
};
use sea_orm::SqlxPostgresConnector;
use std::io::{Cursor, Write};
use tower::ServiceExt;
use uuid::Uuid;

mod activity;
mod byoc_history;
mod executable_permissions;
mod history;
#[cfg(debug_assertions)]
mod playtest_grant;
mod unlock;

fn signed_in(req: &mut Request, user: &CurrentUser) {
    use crate::middlewares::privilege_authentication::VerifiedSessionClaims;
    use crate::services::token::Claims;
    let now = chrono::Utc::now().timestamp();
    req.extensions_mut().insert(VerifiedSessionClaims(Claims {
        sub: user.id.to_string(),
        name: user.name.clone(),
        stamp: user.security_stamp.clone(),
        role: user.role as i16,
        iat: now,
        exp: now + 3600,
    }));
    req.extensions_mut().insert(user.clone());
}

fn zip(extra: bool) -> Vec<u8> {
    zip_with_version(extra.then_some("private candidate contents"))
}

fn zip_with_version(version: Option<&str>) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("Dockerfile", opts).unwrap();
    z.write_all(b"FROM scratch\n").unwrap();
    if let Some(version) = version {
        z.start_file("src/version.txt", opts).unwrap();
        z.write_all(version.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

async fn request(
    router: &Router,
    method: &str,
    challenge: i32,
    resource: &str,
    user: Option<&CurrentUser>,
    body: Body,
) -> Response {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/game/1/ad/challenges/{challenge}/{resource}"))
        .header(
            header::CONTENT_TYPE,
            if matches!(resource, "patch-unlock" | "dev-playtest-unlock")
                || resource.ends_with("/activate")
            {
                "application/json"
            } else {
                "application/zip"
            },
        )
        .body(body)
        .unwrap();
    if let Some(user) = user {
        signed_in(&mut req, user);
    }
    router.clone().oneshot(req).await.unwrap()
}

struct Fixture {
    db: crate::utils::test_database::TestDatabase,
    state: SharedState,
    user: CurrentUser,
    source: Vec<u8>,
}

async fn fixture() -> Fixture {
    let db = crate::utils::test_database::TestDatabase::new("ad_patch_preview").await;
    sqlx::raw_sql(r#"
        CREATE TABLE "Games" (id INTEGER PRIMARY KEY, deletion_pending BOOLEAN, practice_mode BOOLEAN, start_time_utc TIMESTAMPTZ, end_time_utc TIMESTAMPTZ);
        CREATE TABLE "Teams" (id INTEGER PRIMARY KEY, captain_id UUID, deletion_pending BOOLEAN DEFAULT false);
        CREATE TABLE "TeamMembers" (team_id INTEGER, user_id UUID);
        CREATE TABLE "AspNetUsers" (id UUID PRIMARY KEY, role SMALLINT, email_confirmed BOOLEAN, security_stamp TEXT);
        CREATE TABLE "UserParticipations" (user_id UUID, game_id INTEGER, team_id INTEGER, participation_id INTEGER);
        CREATE TABLE "Participations" (id INTEGER PRIMARY KEY, game_id INTEGER, team_id INTEGER, status SMALLINT, token TEXT DEFAULT 'fixture', writeup_id INTEGER, division_id INTEGER, suspicion_score INTEGER DEFAULT 0);
        CREATE TABLE "IdentityObservations" (user_id UUID, game_id INTEGER, team_id INTEGER, participation_id INTEGER, observed_at_utc TIMESTAMPTZ);
        CREATE TABLE "GameChallenges" (id INTEGER PRIMARY KEY, game_id INTEGER, "Type" SMALLINT, ad_self_hosted BOOLEAN, is_enabled BOOLEAN DEFAULT true, review_status SMALLINT DEFAULT 0, deletion_pending BOOLEAN DEFAULT false);
        CREATE TABLE "AdTeamServices" (id INTEGER PRIMARY KEY, game_id INTEGER, participation_id INTEGER, challenge_id INTEGER);
        CREATE TABLE "Divisions" (id INTEGER PRIMARY KEY, game_id INTEGER, default_permissions INTEGER);
        CREATE TABLE "DivisionChallengeConfigs" (division_id INTEGER, challenge_id INTEGER, permissions INTEGER);
        INSERT INTO "Games" VALUES (1,false,true,now()-interval '1 hour',now()+interval '1 hour');
        INSERT INTO "Divisions" VALUES (7,1,256);
        INSERT INTO "GameChallenges" (id,game_id,"Type",ad_self_hosted) VALUES (10,1,4,false),(11,1,4,true),(12,1,4,false),(13,1,4,false);
        INSERT INTO "Participations" (id,game_id,team_id,status,division_id) VALUES (3,1,2,1,7),(6,1,5,1,7);
        INSERT INTO "AdTeamServices" VALUES (20,1,3,10),(21,1,3,11),(22,1,6,12),(23,1,3,13);
    "#).execute(&db.pool).await.unwrap();
    sqlx::raw_sql(crate::migrations::m0366_ad_patch_starters::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::raw_sql(crate::migrations::m0367_ad_patch_revisions::UP_SQL)
        .execute(&db.pool)
        .await
        .unwrap();
    for migration in [
        crate::migrations::m0378_ad_ssh_sources::UP_SQL,
        crate::migrations::m0380_ad_shared_patch_changes::UP_SQL,
        crate::migrations::m0385_ad_zip_access::ACCESS_SQL,
        crate::migrations::m0386_ad_patch_unlocks::ACCESS_SQL,
        crate::migrations::m0387_starter_download_after_unlock::UP_SQL,
        crate::migrations::m0405_ad_zip_sharing::UP_SQL,
        crate::migrations::m0388_ad_patch_edit_policy::POLICY_SQL,
        crate::migrations::m0391_ad_patch_executable_permissions::UP_SQL,
        crate::migrations::m0391_ad_patch_executable_permissions::UP_SQL,
    ] {
        sqlx::raw_sql(migration).execute(&db.pool).await.unwrap();
    }
    sqlx::raw_sql(r#"ALTER TABLE "Games" ADD COLUMN ad_reset_cooldown_minutes integer;
        ALTER TABLE "GameChallenges" ADD COLUMN ad_allow_self_reset boolean DEFAULT false,
          ADD COLUMN runtime_profile text, ADD COLUMN build_status integer DEFAULT 0, ADD COLUMN build_image_digest text,
          ADD COLUMN container_image text, ADD COLUMN build_context_subdir text;
        ALTER TABLE "AdTeamServices" ADD COLUMN host text, ADD COLUMN port integer, ADD COLUMN container_id text,
          ADD COLUMN published_image_backend text, ADD COLUMN published_image_ref text,
          ADD COLUMN previous_image_ref text, ADD COLUMN last_reset_at timestamptz;
        ALTER TABLE "AdPatchStarters" ADD COLUMN runtime_image_ref text"#)
        .execute(&db.pool).await.unwrap();
    for migration in [
        crate::migrations::CONTROL_JOBS_SQL,
        crate::migrations::m0370_ad_patch_build_queue::UP_SQL,
        crate::migrations::m0373_ad_patch_candidate_image_digests::UP_SQL,
        crate::migrations::m0375_ad_patch_registry_receipt::UP_SQL,
        crate::migrations::m0376_ad_patch_activation::UP_SQL,
        crate::migrations::m0386_ad_patch_unlocks::WORKER_SQL,
        crate::migrations::m0388_ad_patch_edit_policy::ACTIVATION_SQL,
        crate::migrations::m0389_native_patch_builds::UP_SQL,
        crate::migrations::m0389_native_patch_builds::UP_SQL,
        crate::migrations::m0390_large_patch_images::UP_SQL,
        crate::migrations::m0390_large_patch_images::UP_SQL,
        crate::migrations::m0392_ad_patch_runtime_generations::LINEAGE_SQL,
        crate::migrations::m0392_ad_patch_runtime_generations::LINEAGE_SQL,
        crate::migrations::m0393_error_inbox::UP_SQL,
        crate::migrations::m0396_patch_image_identity::UP_SQL,
        crate::migrations::m0396_patch_image_identity::UP_SQL,
        crate::migrations::m0403_ad_deployed_revisions::UP_SQL,
        crate::migrations::m0407_ad_service_cooldowns::UP_SQL,
        crate::migrations::m0407_ad_service_cooldowns::UP_SQL,
    ] {
        sqlx::raw_sql(migration).execute(&db.pool).await.unwrap();
    }
    let user = CurrentUser {
        id: Uuid::new_v4(),
        name: "player".into(),
        role: crate::utils::enums::Role::User,
        security_stamp: "stamp".into(),
    };
    for sql in [
        r#"INSERT INTO "Teams" (id,captain_id) VALUES (2,$1)"#,
        r#"INSERT INTO "AspNetUsers" VALUES ($1,1,true,'stamp')"#,
        r#"INSERT INTO "UserParticipations" VALUES ($1,1,2,3)"#,
        r#"INSERT INTO "IdentityObservations" VALUES ($1,1,2,3,now())"#,
    ] {
        sqlx::query(sql)
            .bind(user.id)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let source = zip(false);
    let original = PatchManifest::from_zip(&source).unwrap().tree_id();
    sqlx::query(r#"INSERT INTO "AdPatchStarters" (challenge_id,tree_id,archive) SELECT id,$1,$2 FROM "GameChallenges" WHERE id<>13"#)
        .bind(&original).bind(&source).execute(&db.pool).await.unwrap();
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks" SELECT id FROM "AdTeamServices""#)
        .execute(&db.pool)
        .await
        .unwrap();
    let st = crate::app_state::AppState::new(
        SqlxPostgresConnector::from_sqlx_postgres_pool(db.pool.clone()),
        Arc::new(crate::models::internal::configs::AppConfig::default()),
        Arc::new(crate::services::cache::InMemoryCache::new()),
        Arc::new(crate::storage::LocalBlobStorage::new(
            std::env::temp_dir().join(Uuid::new_v4().to_string()),
        )),
        crate::services::token::TokenService::new("0123456789abcdef0123456789abcdef", 60),
        Arc::new(crate::services::container::NoopContainerManager),
    );
    Fixture {
        db,
        state: st,
        user,
        source,
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn native_revision_queue_reports_game_on_base_failure() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let router = super::super::web_router().with_state(state.clone());
    assert_eq!(
        history::save(&router, &user, 0, &zip(true)).await.status(),
        StatusCode::OK
    );
    crate::services::ad::patches::builds::tests::exercise_failure(&state).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn native_revision_queue_recovers_and_publishes_atomically() {
    use crate::services::error_inbox::capture::{RequestContext, REQUEST};
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let router = super::super::web_router().with_state(state);
    let reference = Uuid::new_v4();
    let context = RequestContext {
        id: reference,
        route: "/fixture".into(),
        session: Some("patch-test-session".into()),
    };
    assert_eq!(
        REQUEST
            .scope(context, history::save(&router, &user, 0, &zip(true)))
            .await
            .status(),
        StatusCode::OK
    );
    crate::services::ad::patches::builds::tests::exercise_queue(&db.pool, reference).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finalized_rounds_release_zip_defaults_and_forward_only_activation() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let editor = crate::controllers::edit::router().with_state(state);
    activity::check_defaults(&db.pool, &editor, &user).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finalized_rounds_release_named_deployments_after_configured_delay() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let editor = crate::controllers::edit::router().with_state(state.clone());
    let player = super::super::web_router().with_state(state);
    activity::check_named(&db.pool, &player, &editor, &user).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn finalized_rounds_release_only_opted_in_challenge_counts() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let editor = crate::controllers::edit::router().with_state(state.clone());
    let player = super::super::web_router().with_state(state);
    activity::check(&db.pool, &player, &editor, &user).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn hosted_and_byoc_source_history_is_team_private() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let router = super::super::web_router()
        .merge(crate::controllers::admin::ad::router())
        .layer(axum::Extension(crate::controllers::fixture_peer()))
        .with_state(state);
    byoc_history::check(&db.pool, &router, &user).await;
    db.close().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn player_download_preview_and_revocation_during_upload() {
    let Fixture {
        db,
        state,
        user,
        source,
    } = fixture().await;
    let original = PatchManifest::from_zip(&source).unwrap().tree_id();
    let router = super::super::web_router().with_state(state);
    let get = |challenge, resource| {
        request(
            &router,
            "GET",
            challenge,
            resource,
            Some(&user),
            Body::empty(),
        )
    };
    assert_eq!(
        request(&router, "GET", 10, "patch-starter", None, Body::empty())
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(10, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    let response = get(10, "patch-preview").await;
    assert_eq!(response.status(), StatusCode::OK);
    let access: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(access["zipPatchEnabled"], true);
    assert_eq!(access["allowStarterDownload"], false);
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=false, allow_starter_download=true WHERE challenge_id=10"#)
        .execute(&db.pool).await.unwrap();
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
        StatusCode::NOT_FOUND
    );
    let download = get(10, "patch-starter").await;
    assert_eq!(download.status(), StatusCode::OK);
    assert_eq!(
        download.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    // Keep both response bodies alive. A third tab must wait briefly for
    // capacity without reading the archive or holding a roster transaction.
    let second = get(10, "patch-starter").await;
    assert_eq!(second.status(), StatusCode::OK);
    let mut third = Box::pin(get(10, "patch-starter"));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), &mut third)
            .await
            .is_err(),
        "the third starter download returned before a slot was released"
    );
    drop(second);
    let resumed = third.await;
    assert_eq!(resumed.status(), StatusCode::OK);
    assert_eq!(
        to_bytes(resumed.into_body(), 8192).await.unwrap().as_ref(),
        source.as_slice()
    );
    assert_eq!(
        to_bytes(download.into_body(), 8192).await.unwrap().as_ref(),
        source.as_slice()
    );
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=true WHERE challenge_id=10"#)
        .execute(&db.pool)
        .await
        .unwrap();
    let candidate = zip(true);
    simultaneous_team_uploads(&db.pool, &router, &user, &candidate).await;
    history::check(&db.pool, &router, &user, &source, &candidate).await;
    let report = request(
        &router,
        "POST",
        10,
        "patch-preview",
        Some(&user),
        Body::from(candidate.clone()),
    )
    .await;
    assert_eq!(report.status(), StatusCode::OK);
    let json: serde_json::Value =
        serde_json::from_slice(&to_bytes(report.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"patchAllowed":true,"starterTree":original,"candidateTree":PatchManifest::from_zip(&candidate).unwrap().tree_id(),"baseRevision":3,"changes":[{"path":"src/version.txt","kind":"Added"}]})
    );
    for cid in [11, 12] {
        assert_eq!(
            get(cid, "patch-starter").await.status(),
            StatusCode::NOT_FOUND
        );
    }
    assert_eq!(get(13, "patch-preview").await.status(), StatusCode::OK);
    assert_eq!(
        get(13, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::raw_sql(r#"INSERT INTO "DivisionChallengeConfigs" VALUES (7,10,0)"#)
        .execute(&db.pool)
        .await
        .unwrap();
    assert_eq!(
        get(10, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::raw_sql(r#"DELETE FROM "DivisionChallengeConfigs"; UPDATE "GameChallenges" SET is_enabled=false WHERE id=10"#).execute(&db.pool).await.unwrap();
    assert_eq!(
        get(10, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::raw_sql(r#"UPDATE "GameChallenges" SET is_enabled=true; UPDATE "Games" SET end_time_utc=now()-interval '1 minute'"#).execute(&db.pool).await.unwrap();
    assert_eq!(
        get(10, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::raw_sql(r#"UPDATE "Games" SET end_time_utc=now()+interval '1 day',start_time_utc=now()+interval '1 hour'"#).execute(&db.pool).await.unwrap();
    assert_eq!(
        get(10, "patch-starter").await.status(),
        StatusCode::NOT_FOUND
    );
    sqlx::raw_sql(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour'"#)
        .execute(&db.pool)
        .await
        .unwrap();

    // Revoke membership only once the request has passed initial admission and
    // begun reading the ZIP. A completed comparison must still be withheld.
    let pool = db.pool.clone();
    let stream = futures::stream::once(async move {
        sqlx::query(r#"UPDATE "Teams" SET captain_id = $1 WHERE id=2"#)
            .bind(Uuid::new_v4())
            .execute(&pool)
            .await
            .unwrap();
        Ok::<_, std::io::Error>(bytes::Bytes::from(candidate))
    });
    let revoked = request(
        &router,
        "POST",
        10,
        "patch-preview",
        Some(&user),
        Body::from_stream(stream),
    )
    .await;
    assert_eq!(revoked.status(), StatusCode::FORBIDDEN);
    drop(router);
    db.close().await;
}

async fn simultaneous_team_uploads(
    pool: &PgPool,
    router: &Router,
    captain: &CurrentUser,
    candidate: &[u8],
) {
    let mut users = vec![captain.clone()];
    for team in 30..34 {
        let user = CurrentUser {
            id: Uuid::new_v4(),
            ..captain.clone()
        };
        let mut tx = pool.begin().await.unwrap();
        for sql in [
            r#"INSERT INTO "Teams" (id,captain_id) VALUES ($1,$2)"#,
            r#"INSERT INTO "UserParticipations" VALUES ($2,1,$1,$1)"#,
            r#"INSERT INTO "IdentityObservations" VALUES ($2,1,$1,$1,now())"#,
        ] {
            sqlx::query(sql)
                .bind(team)
                .bind(user.id)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        sqlx::query(r#"INSERT INTO "AspNetUsers" VALUES ($1,1,true,'stamp')"#)
            .bind(user.id)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            r#"INSERT INTO "Participations" (id, game_id,team_id,status) VALUES ($1,1,$1,1)"#,
        )
        .bind(team)
        .execute(&mut *tx)
        .await
        .unwrap();
        sqlx::query(r#"INSERT INTO "AdTeamServices" VALUES ($1,1,$1,10)"#)
            .bind(team)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(r#"INSERT INTO "AdPatchUnlocks" VALUES ($1)"#)
            .bind(team)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        users.push(user);
    }
    let barrier = Arc::new(tokio::sync::Barrier::new(users.len()));
    let requests = users.iter().map(|user| {
        let barrier = Arc::clone(&barrier);
        async move {
            let bytes = bytes::Bytes::copy_from_slice(candidate);
            let len = bytes.len();
            let stream = futures::stream::once(async move {
                barrier.wait().await;
                Ok::<_, std::io::Error>(bytes)
            });
            let mut req = Request::post("/api/game/1/ad/challenges/10/patch-preview")
                .header(header::CONTENT_TYPE, "application/zip")
                .header(header::CONTENT_LENGTH, len)
                .body(Body::from_stream(stream))
                .unwrap();
            signed_in(&mut req, user);
            assert_eq!(
                router.clone().oneshot(req).await.unwrap().status(),
                StatusCode::OK
            );
        }
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        futures::future::join_all(requests),
    )
    .await
    .expect("small previews for five teams should be admitted together");
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn policy_fences_saved_and_historical_patch_trees() {
    let Fixture {
        db, state, user, ..
    } = fixture().await;
    let router = super::super::web_router().with_state(state);
    fn archive(paths: &[(&str, u32, &str)]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for &(path, mode, data) in paths {
            z.start_file(
                path,
                zip::write::SimpleFileOptions::default().unix_permissions(mode),
            )
            .unwrap();
            z.write_all(data.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    async fn check_preview(router: &Router, user: &CurrentUser, zip: &[u8], allowed: bool) {
        for base in ["starter", "latest"] {
            let response = request(
                router,
                "POST",
                10,
                &format!("patch-preview?base={base}"),
                Some(user),
                Body::from(zip.to_vec()),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            let body: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                    .unwrap();
            assert_eq!(body["patchAllowed"], allowed, "{base}: {body}");
        }
    }
    let files = [
        ("Dockerfile", 0o644, "FROM scratch"),
        ("contracts/Setup.sol", 0o644, "setup"),
        ("contracts/Editable.sol", 0o644, "original"),
        ("deploy/run", 0o755, "run"),
        ("test/check", 0o644, "check"),
    ];
    let starter = archive(&files);
    sqlx::query(r#"UPDATE "AdPatchStarters" SET archive=$1,tree_id=$2 WHERE challenge_id=10"#)
        .bind(&starter)
        .bind(PatchManifest::from_zip(&starter).unwrap().tree_id())
        .execute(&db.pool)
        .await
        .unwrap();
    let mut invalid = files;
    invalid[1].2 = "changed";
    check_preview(&router, &user, &archive(&invalid), true).await;
    assert_eq!(
        history::save(&router, &user, 0, &archive(&invalid))
            .await
            .status(),
        StatusCode::OK
    );
    crate::services::ad::patches::edit_policy::configure(
        &db.pool,
        10,
        "contracts".into(),
        vec!["contracts/Setup.sol".into()],
    )
    .await
    .unwrap();
    // The latest saved tree predates the policy. An empty latest diff must
    // still reject its protected edit using the complete candidate manifest.
    check_preview(&router, &user, &archive(&invalid), false).await;
    let eligible = |revision| {
        sqlx::query_scalar::<_,bool>(r#"SELECT EXISTS(SELECT 1 FROM "AdPatchPermittedRevisions" WHERE service_id=20 AND revision=$1)"#).bind(revision).fetch_one(&db.pool)
    };
    assert!(!eligible(1i32).await.unwrap());
    for idx in [0, 1, 3, 4] {
        let mut modified = files;
        modified[idx].2 = "changed";
        check_preview(&router, &user, &archive(&modified), false).await;
        assert_eq!(
            history::save(&router, &user, 1, &archive(&modified))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
    let mut changed = files.to_vec();
    changed.remove(1);
    check_preview(&router, &user, &archive(&changed), false).await;
    assert_eq!(
        history::save(&router, &user, 1, &archive(&changed))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    let mut changed = files;
    changed[1].1 = 0o755;
    check_preview(&router, &user, &archive(&changed), false).await;
    assert_eq!(
        history::save(&router, &user, 1, &archive(&changed))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    changed = files;
    changed[2].0 = "contracts2/new";
    check_preview(&router, &user, &archive(&changed), false).await;
    assert_eq!(
        history::save(&router, &user, 1, &archive(&changed))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    changed[2].0 = "contracts/Renamed.sol";
    check_preview(&router, &user, &archive(&changed), true).await;
    assert_eq!(
        history::save(&router, &user, 1, &archive(&changed))
            .await
            .status(),
        StatusCode::OK
    );
    assert!(eligible(2i32).await.unwrap());
    db.close().await;
}
