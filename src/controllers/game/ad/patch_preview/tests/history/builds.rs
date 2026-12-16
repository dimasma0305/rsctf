use super::*;

async fn request(
    router: &Router,
    method: &str,
    challenge: i32,
    route: &str,
    user: Option<&CurrentUser>,
    body: Body,
) -> Response {
    let response = super::request(router, method, challenge, route, user, body).await;
    if response.status() != StatusCode::TOO_MANY_REQUESTS {
        return response;
    }
    let seconds: u64 = response.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(seconds <= 10);
    tokio::time::sleep(std::time::Duration::from_secs(seconds + 1)).await;
    super::request(router, method, challenge, route, user, Body::empty()).await
}

fn archive(marker: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("Dockerfile", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"FROM scratch\n").unwrap();
    zip.start_file("src/version", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(marker.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn path(revision: &Value) -> String {
    format!(
        "patch-revisions/{}/build?service=30&commit={}",
        revision["revision"],
        revision["commitId"].as_str().unwrap()
    )
}

pub(super) async fn check(
    pool: &PgPool,
    router: &Router,
    owner: &CurrentUser,
    outsider: &CurrentUser,
) {
    let first = json(save_to(router, owner, 30, 5, &archive("one")).await).await;
    let route = path(&first);
    let read = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(read["available"], true);
    assert_eq!(read["status"], "Queued");
    assert_eq!(read["phase"], "Queued");
    assert_eq!(read["staged"], false);
    assert_eq!(read["canActivate"], false);
    assert_eq!(
        request(router, "GET", 10, &route, Some(outsider), Body::empty())
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(router, "POST", 10, &route, Some(outsider), Body::empty())
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(router, "GET", 10, &route, None, Body::empty())
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let replay = json(request(router, "POST", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(replay["attempt"], read["attempt"]);
    let second = json(save_to(router, owner, 30, 6, &archive("two")).await).await;
    let replaced = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(replaced["status"], "Replaced");
    assert_eq!(replaced["active"], false);
    // A newer candidate cannot retire the live image. Simulate an upgrade
    // with one retained activation, then expiry of the control job.
    sqlx::raw_sql(r#"
        UPDATE "AdTeamServices" SET host='127.0.0.1',port=8080,container_id='current',
          published_image_backend='current',published_image_ref='live' WHERE id=30;
        INSERT INTO "ControlPlaneJobs"(id,scope_key,operation_id,fingerprint,game_id,challenge_id,
          kind,status,created_at_utc,finished_at_utc,result,input)
        SELECT gen_random_uuid(),'ad-service:30',gen_random_uuid(),repeat('a',64),game_id,challenge_id,
          'AdActivate',2,now(),now(),'{"reset":true}',jsonb_build_object('serviceId',id,
          'participationId',participation_id,'candidateRevision',6,'candidateImageRef','live')
          FROM "AdTeamServices" WHERE id=30;
    "#).execute(pool).await.unwrap();
    let removed =
        sqlx::query(r#"DELETE FROM "AdDeployedPatchImages" WHERE service_id=30 AND revision=6"#)
            .execute(pool)
            .await
            .unwrap();
    assert_eq!(removed.rows_affected(), 1);
    sqlx::raw_sql(crate::migrations::m0403_ad_deployed_revisions::UP_SQL)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"DELETE FROM "ControlPlaneJobs" WHERE scope_key='ad-service:30'"#)
        .execute(pool)
        .await
        .unwrap();
    let live = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(live["active"], true);
    assert_eq!(live["staged"], false);
    sqlx::query(r#"UPDATE "AdTeamServices" SET published_image_backend='old' WHERE id=30"#)
        .execute(pool)
        .await
        .unwrap();
    let stale = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(stale["active"], false);
    let route = path(&second);
    let queued = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(queued["status"], "Queued");
    sqlx::query(r#"UPDATE "AdPatchBuilds" SET status='Failed',phase=NULL,failure_code='CompilationFailed',elapsed_ms=123,
        error_request_id='018f47d2-0c9a-4b31-8d1f-a1976639466f',error_session_hash='retired-session'
        WHERE service_id=30 AND revision=7"#).execute(pool).await.unwrap();
    let failed = json(request(router, "GET", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(failed["failureCode"], "CompilationFailed");
    assert_eq!(failed["elapsedMs"], 123);
    let replay = json(request(router, "POST", 10, &route, Some(owner), Body::empty()).await).await;
    assert_eq!(replay["status"], "Failed");
    let retry = format!(
        "{route}&previousAttempt={}",
        failed["attempt"].as_str().unwrap()
    );
    let retried = json(request(router, "POST", 10, &retry, Some(owner), Body::empty()).await).await;
    assert_eq!(retried["status"], "Queued");
    assert!(retried["failureCode"].is_null());
    assert_ne!(retried["attempt"], queued["attempt"]);
    let origin: (Option<uuid::Uuid>, Option<String>) = sqlx::query_as(
        r#"SELECT error_request_id,error_session_hash FROM "AdPatchBuilds" WHERE service_id=30 AND revision=7"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        origin,
        (None, None),
        "retry must retire the previous diagnostic owner"
    );
    let before: i64 =
        sqlx::query_scalar(r#"SELECT count(*) FROM "AdPatchBuilds" WHERE service_id=30"#)
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query(r#"DELETE FROM "AdPatchUnlocks" WHERE service_id=30"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        save_to(router, owner, 30, 7, &archive("locked"))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(router, "POST", 10, &retry, Some(owner), Body::empty())
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let after: i64 =
        sqlx::query_scalar(r#"SELECT count(*) FROM "AdPatchBuilds" WHERE service_id=30"#)
            .fetch_one(pool)
            .await
            .unwrap();
    assert_eq!(before, after);
    sqlx::query(r#"INSERT INTO "AdPatchUnlocks"(service_id) VALUES(30)"#)
        .execute(pool)
        .await
        .unwrap();
}
