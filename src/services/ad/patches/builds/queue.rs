use super::{runner::Candidate, Failure, PROFILE};
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use std::time::Duration;
use uuid::Uuid;

pub(crate) fn profile() -> String {
    hex::encode(Sha256::digest(PROFILE))
}

#[derive(sqlx::FromRow)]
pub(super) struct Job {
    pub game_id: i32,
    pub error_session_hash: Option<String>,
    pub error_request_id: Option<Uuid>,
    pub service_id: i32,
    pub revision: i32,
    pub attempt: Uuid,
    pub claim: Uuid,
}

#[derive(sqlx::FromRow)]
pub(super) struct Inputs {
    pub archive: Vec<u8>,
    pub tree_id: String,
    pub base: Option<String>,
    pub container_image: Option<String>,
    pub archive_build: bool,
    pub recipe: Option<String>,
    pub runtime_profile: Option<String>,
    pub container_id: Option<String>,
}

pub(crate) async fn enqueue(
    db: &mut PgConnection,
    service: i32,
    revision: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(1734271012,$1)")
        .bind(service)
        .execute(&mut *db)
        .await?;
    // A repeated save must retain its original attempt and completed result.
    sqlx::query(
        r#"UPDATE "AdPatchBuilds" SET status='Replaced'
        WHERE service_id=$1 AND status='Queued' AND revision<$2"#,
    )
    .bind(service)
    .bind(revision)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        r#"INSERT INTO "AdPatchBuilds"(service_id,revision,attempt,status,profile,phase,error_request_id,error_session_hash)
        SELECT $1,$2,$3,'Queued',$4,'Queued',$5,$6 FROM "AdPatchPermittedRevisions" p
        JOIN "AdPatchZipEligibleServices" e USING(service_id)
        WHERE p.service_id=$1 AND p.revision=$2
        ON CONFLICT(service_id,revision) DO NOTHING"#,
    )
    .bind(service)
    .bind(revision)
    .bind(Uuid::new_v4())
    .bind(profile())
    .bind(crate::services::error_inbox::capture::request_id())
    .bind(crate::services::error_inbox::capture::request_session())
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn next_challenge(db: &mut PgConnection) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT e.challenge_id FROM "AdPatchBuilds" b
        JOIN "AdPatchZipEligibleServices" e USING(service_id)
        WHERE b.status IN ('Queued','Building')
        AND NOT EXISTS(SELECT 1 FROM "AdPatchOnlineBuilders" w WHERE w.challenge_id=e.challenge_id)
        ORDER BY b.queued_at,b.service_id LIMIT 1"#,
    )
    .fetch_optional(db)
    .await
}

pub(super) async fn register(db: &mut PgConnection, challenge: i32) -> Result<bool, sqlx::Error> {
    let owned: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock(1734271011,$1)")
        .bind(challenge)
        .fetch_one(&mut *db)
        .await?;
    if !owned {
        return Ok(false);
    }
    sqlx::query(
        r#"INSERT INTO "AdPatchBuilders"(challenge_id,profile,backend_pid)
        VALUES($1,$2,pg_backend_pid()) ON CONFLICT(challenge_id) DO UPDATE
        SET profile=excluded.profile,backend_pid=excluded.backend_pid"#,
    )
    .bind(challenge)
    .bind(profile())
    .execute(db)
    .await?;
    Ok(true)
}

pub(super) async fn claim(
    db: &mut PgConnection,
    challenge: i32,
) -> Result<Option<Job>, sqlx::Error> {
    sqlx::query_as(r#"WITH next AS (
        SELECT b.attempt,st.runtime_generation,s.game_id FROM "AdPatchBuilds" b
        JOIN "AdPatchZipEligibleServices" e USING(service_id)
        JOIN "AdPatchStarters" st USING(challenge_id)
        JOIN "AdTeamServices" s ON s.id=b.service_id AND s.challenge_id=e.challenge_id
        WHERE e.challenge_id=$1 AND b.status IN ('Queued','Building')
        ORDER BY (b.status='Building') DESC,b.queued_at,b.service_id LIMIT 1 FOR UPDATE OF b)
        UPDATE "AdPatchBuilds" b SET status='Building',phase='Preparing',failure_code=NULL,
            profile=$3,claim=$2,claimed_by=pg_backend_pid(),runtime_generation=next.runtime_generation
        FROM next WHERE b.attempt=next.attempt RETURNING next.game_id,b.service_id,b.revision,
            b.attempt,b.claim,b.error_request_id,b.error_session_hash"#)
        .bind(challenge).bind(Uuid::new_v4()).bind(profile()).fetch_optional(db).await
}

pub(super) async fn inputs(db: &mut PgConnection, job: &Job) -> Result<Inputs, sqlx::Error> {
    sqlx::query_as(
        r#"SELECT st.archive,r.tree_id,st.runtime_image_ref AS base,st.build_dockerfile AS recipe,
        ch.runtime_profile,s.container_id,ch.container_image,
        ch.build_context_subdir IS NOT NULL AS archive_build
        FROM "AdPatchBuilds" b JOIN "AdPatchRevisions" r USING(service_id,revision)
        JOIN "AdPatchZipEligibleServices" e USING(service_id)
        JOIN "AdPatchStarters" st USING(challenge_id)
        JOIN "GameChallenges" ch ON ch.id=e.challenge_id
        JOIN "AdTeamServices" s ON s.id=b.service_id
        WHERE b.attempt=$1 AND b.claim=$2 AND b.claimed_by=pg_backend_pid() AND b.status='Building'
          AND b.runtime_generation=st.runtime_generation"#,
    )
    .bind(job.attempt)
    .bind(job.claim)
    .fetch_one(db)
    .await
}

pub(super) async fn phase(
    db: &mut PgConnection,
    job: &Job,
    phase: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(r#"UPDATE "AdPatchBuilds" SET phase=$3 WHERE attempt=$1 AND claim=$2 AND status='Building'"#)
        .bind(job.attempt).bind(job.claim).bind(phase).execute(db).await?;
    Ok(())
}

pub(super) async fn fail(
    db: &mut PgConnection,
    job: &Job,
    reason: Failure,
    elapsed: Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(r#"UPDATE "AdPatchBuilds" SET status='Failed',failure_code=$3,phase=NULL,
        elapsed_ms=$4,claim=NULL,claimed_by=NULL WHERE attempt=$1 AND claim=$2 AND status='Building'"#)
        .bind(job.attempt).bind(job.claim).bind(reason.code())
        .bind(i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)).execute(db).await?;
    Ok(())
}

pub(super) async fn publish(
    db: &mut PgConnection,
    job: &Job,
    candidate: Candidate,
) -> anyhow::Result<()> {
    let mut tx = db.begin().await?;
    // Match the request-side roster and history fences before touching a build
    // row. A policy change, revoked unlock, or newer save wins before publication.
    let owner: (i32, i32) = sqlx::query_as(
        r#"SELECT p.team_id,s.challenge_id FROM "AdTeamServices" s
        JOIN "Participations" p ON p.id=s.participation_id WHERE s.id=$1"#,
    )
    .bind(job.service_id)
    .fetch_one(&mut *tx)
    .await?;
    crate::utils::single_flight::acquire_transaction_advisory_lock_shared(
        &mut tx,
        &crate::services::live_roster::lock_key(owner.0),
    )
    .await?;
    crate::utils::single_flight::acquire_transaction_advisory_lock(
        &mut tx,
        &format!("ad-patch-history:{}", job.service_id),
    )
    .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1734271012,$1)")
        .bind(job.service_id)
        .execute(&mut *tx)
        .await?;
    let valid: Option<i32> = sqlx::query_scalar(
        r#"
        SELECT b.service_id FROM "AdPatchBuilds" b
        JOIN "AdTeamServices" s ON s.id=b.service_id
        JOIN "GameChallenges" ch ON ch.id=s.challenge_id
        JOIN "Games" g ON g.id=s.game_id
        JOIN "Participations" p ON p.id=s.participation_id
        JOIN "Teams" t ON t.id=p.team_id
        JOIN "AdPatchStarters" st ON st.challenge_id=ch.id
        JOIN "AdPatchUnlocks" u ON u.service_id=s.id
        WHERE b.attempt=$1 AND b.claim=$2 AND b.status='Building' AND st.runtime_image_ref=$3
        AND b.runtime_generation=st.runtime_generation
        AND b.claimed_by=pg_backend_pid() AND st.build_dockerfile IS NOT DISTINCT FROM $4
        AND NOT EXISTS(SELECT 1 FROM "AdPatchBuilds" newer WHERE newer.service_id=b.service_id
            AND newer.queued_at>b.queued_at AND newer.status IN ('Queued','Building','Ready'))
        FOR SHARE OF g,ch,s,p,t,st,u FOR UPDATE OF b"#,
    )
    .bind(job.attempt)
    .bind(job.claim)
    .bind(&candidate.base)
    .bind(&candidate.recipe)
    .fetch_optional(&mut *tx)
    .await?;
    anyhow::ensure!(
        valid == Some(job.service_id),
        "patch claim changed before publication"
    );
    sqlx::query(r#"DELETE FROM "AdPatchCandidates" WHERE service_id=$1"#)
        .bind(job.service_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        r#"INSERT INTO "AdPatchCandidates"(service_id,revision,digest,archive_bytes,
        manifest_digest,config_digest,local_image_ref,local_daemon_id)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8)"#,
    )
    .bind(job.service_id)
    .bind(job.revision)
    .bind(&candidate.image.archive_digest)
    .bind(i64::try_from(candidate.image.archive.len)?)
    .bind(&candidate.image.manifest)
    .bind(&candidate.image.config)
    .bind(&candidate.local_id)
    .bind(&candidate.daemon)
    .execute(&mut *tx)
    .await?;
    use tokio::io::AsyncReadExt;
    let mut archive = tokio::fs::File::from_std(candidate.image.archive.reader()?);
    let mut remaining = candidate.image.archive.len;
    let mut block = vec![0; 1024 * 1024];
    let mut part = 0i32;
    while remaining > 0 {
        let size = remaining.min(block.len() as u64) as usize;
        archive.read_exact(&mut block[..size]).await?;
        sqlx::query(
            r#"INSERT INTO "AdPatchCandidateChunks"(service_id,part,payload) VALUES($1,$2,$3)"#,
        )
        .bind(job.service_id)
        .bind(part)
        .bind(&block[..size])
        .execute(&mut *tx)
        .await?;
        remaining -= size as u64;
        part += 1;
    }
    sqlx::query(
        r#"UPDATE "AdPatchBuilds" SET status='Replaced' WHERE service_id=$1 AND status='Ready'"#,
    )
    .bind(job.service_id)
    .execute(&mut *tx)
    .await?;
    let changed=sqlx::query(r#"UPDATE "AdPatchBuilds" SET status='Ready',phase='Ready',claim=NULL,
        claimed_by=NULL,failure_code=NULL,elapsed_ms=$3 WHERE attempt=$1 AND claim=$2 AND status='Building'
        AND EXISTS(SELECT 1 FROM "AdPatchZipEligibleServices" e WHERE e.service_id="AdPatchBuilds".service_id)
        AND EXISTS(SELECT 1 FROM "AdPatchPermittedRevisions" p
            WHERE p.service_id="AdPatchBuilds".service_id AND p.revision="AdPatchBuilds".revision)"#)
        .bind(job.attempt).bind(job.claim).bind(candidate.elapsed_ms).execute(&mut *tx).await?.rows_affected();
    anyhow::ensure!(changed == 1, "patch claim was superseded");
    tx.commit().await?;
    Ok(())
}
