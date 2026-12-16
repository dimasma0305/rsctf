use super::*;
use crate::services::ad::patches::activity::{publication_terms, RevisionId};
use uuid::Uuid;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BuildQuery {
    service: i32,
    commit: String,
    previous_attempt: Option<Uuid>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildStatus {
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    publish_after_ticks: Option<i32>,
    #[serde(flatten)]
    build: CurrentBuild,
}

#[derive(sqlx::FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
struct CurrentBuild {
    status: Option<String>,
    phase: Option<String>,
    failure_code: Option<String>,
    elapsed_ms: Option<i64>,
    attempt: Option<Uuid>,
    #[serde(skip)]
    profile: Option<String>,
    #[serde(skip)]
    runtime_profile: Option<String>,
    #[serde(skip)]
    container_id: Option<String>,
    staged: bool,
    can_activate: bool,
    active: bool,
}

pub async fn build(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, challenge, revision)): Path<(i32, i32, i32)>,
    method: axum::http::Method,
    axum::extract::Query(query): axum::extract::Query<BuildQuery>,
) -> AppResult<Response> {
    let who = caller(&st, &user, game).await?;
    let (mut roster, service, starter) = lock_source(st.pg(), who, challenge).await?;
    starter.ok_or_else(missing)?;
    if service != query.service {
        return Err(AppError::not_found("Private revision not found"));
    }
    let db = &mut **roster.transaction_mut();
    let mutate = method == axum::http::Method::POST;
    // Serialize admission across teammates and distinct revisions without upgrading
    // the shared roster lock (two concurrent lock upgrades can deadlock).
    if mutate {
        sqlx::query("SELECT pg_advisory_xact_lock(1734271012, $1)")
            .bind(service)
            .execute(&mut *db)
            .await
            .map_err(super::revisions::db_error)?;
    }
    let mut build = sqlx::query_as::<_, CurrentBuild>(r#"
        SELECT b.status,b.phase,b.failure_code,b.elapsed_ms,b.attempt,
               COALESCE((SELECT profile FROM "AdPatchOnlineBuilders" WHERE challenge_id=$4),$5) AS profile,
               ch.runtime_profile,s.container_id,
               (COALESCE(c.registry_image_ref,c.local_image_ref) IS NOT NULL AND b.status='Ready') AS staged,
               EXISTS(SELECT 1 FROM "AdPatchActivationTargets" t
                      WHERE t.service_id=r.service_id AND t.revision=r.revision AND t.attempt=b.attempt) AS can_activate,
               COALESCE(COALESCE(d.revision=r.revision,COALESCE(c.registry_image_ref,c.local_image_ref)=s.published_image_ref)
                        AND s.published_image_backend=s.container_id
                        AND s.host<>'' AND s.port BETWEEN 1 AND 65535,false) AS active
        FROM "AdPatchRevisions" r LEFT JOIN "AdPatchBuilds" b USING(service_id,revision)
        JOIN "AdTeamServices" s ON s.id=r.service_id
        JOIN "GameChallenges" ch ON ch.id=s.challenge_id
        LEFT JOIN "AdDeployedPatchImages" d ON d.service_id=s.id AND d.image_ref=s.published_image_ref
        LEFT JOIN "AdPatchCandidates" c ON c.service_id=r.service_id AND c.revision=r.revision
        WHERE r.service_id=$1 AND r.revision=$2 AND r.commit_id=$3"#)
        .bind(service).bind(revision).bind(query.commit).bind(challenge)
        .bind(crate::services::ad::patches::builds::profile())
        .fetch_optional(&mut *db).await.map_err(super::revisions::db_error)?
        .ok_or_else(|| AppError::not_found("Private revision not found"))?;
    let retry = matches!(build.status.as_deref(), Some("Failed" | "Replaced"))
        && query.previous_attempt == build.attempt;
    if mutate && !build.active && (build.status.is_none() || retry) {
        let permitted: bool = sqlx::query_scalar(
            r#"SELECT EXISTS(SELECT 1 FROM "AdPatchPermittedRevisions" WHERE service_id=$1 AND revision=$2)"#,
        ).bind(service).bind(revision).fetch_one(&mut *db).await.map_err(super::revisions::db_error)?;
        if !permitted {
            return Err(AppError::bad_request(
                "The saved revision violates the challenge's file or executable permission rules",
            ));
        }
        let profile = build
            .profile
            .as_ref()
            .ok_or_else(|| AppError::unavailable("Patch builder is offline"))?;
        let new = Uuid::new_v4();
        sqlx::query(r#"INSERT INTO "AdPatchBuilds"(service_id,revision,attempt,status,profile,error_request_id,error_session_hash)
          VALUES($1,$2,$3,'Queued',$4,$6,$7) ON CONFLICT(service_id,revision) DO UPDATE
          SET attempt=excluded.attempt,status='Queued',profile=excluded.profile,claim=NULL,claimed_by=NULL,
              phase='Queued',failure_code=NULL,elapsed_ms=NULL,queued_at=clock_timestamp(),
              error_request_id=excluded.error_request_id,error_session_hash=excluded.error_session_hash
          WHERE "AdPatchBuilds".status IN ('Failed','Replaced') AND "AdPatchBuilds".attempt=$5"#)
          .bind(service).bind(revision).bind(new).bind(profile).bind(build.attempt)
          .bind(crate::services::error_inbox::capture::request_id())
          .bind(crate::services::error_inbox::capture::request_session())
          .execute(&mut *db).await.map_err(|e| if crate::utils::error::is_unique_violation(&e) {
              AppError::conflict("Another revision is building for this service")
          } else { super::revisions::db_error(e) })?;
        build.status = Some("Queued".into());
        build.phase = Some("Queued".into());
        build.failure_code = None;
        build.elapsed_ms = None;
        build.attempt = Some(new);
        build.active = false;
    }
    let publish_after_ticks = if build.can_activate {
        publication_terms(db, who, RevisionId(service, revision))
            .await?
            .map(|(ticks, _)| ticks)
    } else {
        None
    };
    roster.release().await?;
    if build.can_activate {
        build.can_activate = crate::services::container::stateless::supports_patch_activation(
            &st,
            service,
            build.runtime_profile.as_deref(),
            build.container_id.as_deref(),
        )
        .await?;
    }
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(BuildStatus {
            available: build.profile.is_some(),
            publish_after_ticks,
            build,
        }),
    )
        .into_response())
}
