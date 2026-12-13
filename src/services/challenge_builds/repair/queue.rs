//! The repair row doubles as a durable, one-item-per-challenge queue. Do not
//! enqueue a normal ChallengeBuild job: that marks the published image Queued.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::*;
use crate::services::container::ContainerBackendKind;
use crate::services::container_policy::BUILD_IMAGES_ON_DEMAND_KEY;
use sqlx::PgPool;
use tokio::time::MissedTickBehavior;

const PAGE_SIZE: i64 = 32;

#[derive(sqlx::FromRow)]
pub(super) struct Candidate {
    pub(super) id: i32,
    pub(super) digest: String,
    destination: String,
    profile: Option<String>,
    archive: String,
    selector: String,
    kind: i16,
}

pub(super) async fn page(pool: &PgPool, cursor: i32) -> Result<Vec<Candidate>, sqlx::Error> {
    sqlx::query_as::<_, Candidate>(
        r#"SELECT c.id, c.build_image_digest AS digest, c.container_image AS destination,
                  c.runtime_profile AS profile, c.original_archive_blob_path AS archive,
                  c.build_context_subdir AS selector, c."Type" AS kind
             FROM "GameChallenges" c
             JOIN "Games" g ON g.id = c.game_id
            WHERE c.id > $1 AND c.build_status = 1 AND c.build_image_digest LIKE 'sha256:%'
              AND c.build_context_subdir IS NOT NULL AND btrim(c.build_context_subdir) <> ''
              AND btrim(c.original_archive_blob_path) <> '' AND btrim(c.container_image) <> ''
              AND c.workload_spec IS NULL AND NOT c.deletion_pending AND NOT g.deletion_pending
              AND (c."Type" IN (1,3) OR (c."Type" IN (4,5) AND NOT c.ad_self_hosted
                   AND g.ad_scoring_start_round IS NULL AND g.koth_scoring_start_round IS NULL))
              AND NOT EXISTS (SELECT 1 FROM "ChallengeImageRepairs" r WHERE r.challenge_id = c.id)
            ORDER BY c.id LIMIT $2"#,
    )
    .bind(cursor)
    .bind(PAGE_SIZE)
    .fetch_all(pool)
    .await
}

pub(super) async fn enqueue(pool: &PgPool, row: &Candidate) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        r#"WITH current_image AS (
               SELECT id, build_image_digest FROM "GameChallenges"
                WHERE id = $1 AND build_status = 1 AND build_image_digest = $2
                  AND container_image = $3 AND runtime_profile IS NOT DISTINCT FROM $4
                  AND original_archive_blob_path = $5 AND build_context_subdir = $6
                  AND "Type" = $7 AND workload_spec IS NULL
                  AND NOT deletion_pending FOR SHARE
           )
           INSERT INTO "ChallengeImageRepairs" (challenge_id, source_digest)
           SELECT id, build_image_digest FROM current_image
           ON CONFLICT (challenge_id) DO NOTHING"#,
    )
    .bind(row.id)
    .bind(&row.digest)
    .bind(&row.destination)
    .bind(&row.profile)
    .bind(&row.archive)
    .bind(&row.selector)
    .bind(row.kind)
    .execute(pool)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

pub(super) async fn scan(st: &SharedState, cursor: &mut i32) -> AppResult<()> {
    let rows = page(st.pg(), *cursor).await?;
    if rows.is_empty() {
        *cursor = 0;
        return Ok(());
    }
    let policy = ContainerPolicy::load(st.pg()).await?;
    let docker = std::sync::LazyLock::new(Docker::connect_with_local_defaults);
    for row in &rows {
        *cursor = row.id;
        if !challenge_images::is_local_image_id(&row.digest)
            || !mutable_destination(&row.destination)
            || image_storage::lazy_archive_eligible(
                &policy,
                row.kind,
                Some(&row.archive),
                Some(&row.selector),
                Some(&row.destination),
            )
            || (row.profile.is_none()
                && st.containers.supports_worker_workloads()
                && matches!(row.kind, 1 | 3))
            || !matches!(
                st.containers.profile_backend_kind(row.profile.as_deref()),
                Ok(ContainerBackendKind::Docker)
            )
        {
            continue;
        }
        let docker = docker
            .as_ref()
            .map_err(|_| AppError::unavailable("Docker unavailable"))?;
        match needs_repair(docker, &row.digest, &row.destination).await {
            Ok(true) => {
                if enqueue(st.pg(), row).await? {
                    tracing::info!(challenge = row.id, "queued local runtime image repair");
                }
            }
            Ok(false) => {}
            Err(AppError::Conflict(_)) => {
                tracing::warn!(
                    challenge = row.id,
                    "skipping runtime image with conflicting ownership"
                );
            }
            Err(error) => return Err(error),
        }
    }
    if rows.len() < PAGE_SIZE as usize {
        *cursor = 0;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
pub(super) struct Claim {
    pub(super) challenge_id: i32,
    game_id: i32,
    source_digest: String,
    claimed_until: DateTime<Utc>,
}

pub(super) async fn claim(pool: &PgPool) -> Result<Option<Claim>, sqlx::Error> {
    sqlx::query_as::<_, Claim>(
        r#"WITH candidate AS (
               SELECT r.challenge_id, c.game_id
                 FROM "ChallengeImageRepairs" r
                 JOIN "GameChallenges" c ON c.id = r.challenge_id
                 JOIN "Games" g ON g.id = c.game_id
                WHERE r.next_retry_at <= now() AND (r.claimed_until IS NULL OR r.claimed_until <= now())
                  AND c.build_status = 1 AND c.build_image_digest = r.source_digest
                  AND NOT c.deletion_pending AND NOT g.deletion_pending
                  -- Leave queued managed tags and failed demand retries dormant
                  -- without consuming a lease ahead of eager work. The consumer
                  -- rechecks the full policy and tag normalization after claim.
                  AND NOT (c."Type" IN (1,3)
                       AND btrim(c.container_image) LIKE ANY
                           (ARRAY['rsctf/%','docker.io/rsctf/%','index.docker.io/rsctf/%'])
                       AND EXISTS (SELECT 1 FROM "Configs" WHERE config_key = $1 AND value = 'true'))
                  AND (c."Type" IN (1,3) OR (c."Type" IN (4,5) AND NOT c.ad_self_hosted
                       AND g.ad_scoring_start_round IS NULL AND g.koth_scoring_start_round IS NULL))
                -- Place repeatedly deferred work behind fresh due jobs, so a
                -- few unavailable destinations cannot starve the entire queue.
                ORDER BY GREATEST(r.next_retry_at, r.claimed_until), r.challenge_id
                LIMIT 1 FOR UPDATE OF r SKIP LOCKED
           )
           UPDATE "ChallengeImageRepairs" r
              SET claimed_until = clock_timestamp() + interval '15 minutes'
             FROM candidate WHERE candidate.challenge_id = r.challenge_id
           RETURNING r.challenge_id, candidate.game_id, r.source_digest, r.claimed_until"#,
    )
    .bind(BUILD_IMAGES_ON_DEMAND_KEY)
    .fetch_optional(pool)
    .await
}

pub(super) async fn consume(st: &SharedState) -> AppResult<()> {
    let Some(job) = claim(st.pg()).await? else {
        return Ok(());
    };
    let challenge = {
        let mut connection = st.pg().acquire().await?;
        crate::services::challenge_mutations::load_challenge_locked(
            &mut connection,
            job.game_id,
            job.challenge_id,
        )
        .await?
    };
    if challenge.build_image_digest.as_deref() == Some(job.source_digest.as_str())
        && !image_storage::defer_background_build(st.pg(), &challenge).await?
    {
        let _ = restore(st, &challenge, Origin::Scheduled).await;
    }
    // A finished attempt clears the lease (or the entire row). Only a deferred
    // claim, e.g. a busy Docker daemon, still has the timestamp we acquired.
    sqlx::query(
        r#"UPDATE "ChallengeImageRepairs"
              SET claimed_until = clock_timestamp() + interval '30 seconds'
            WHERE challenge_id = $1 AND claimed_until = $2"#,
    )
    .bind(job.challenge_id)
    .bind(job.claimed_until)
    .execute(st.pg())
    .await?;
    Ok(())
}

/// Registered only by the maintenance owner (all, control, or engine). A
/// stalled build never holds up scanning, cleanup or the scoring scheduler.
pub(crate) async fn supervise(st: SharedState, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    let active = (st.config.runtime_role == crate::models::internal::configs::RuntimeRole::All
        || challenge_images::shared_docker_daemon_acknowledged())
        && (st.containers.backend_kind() == ContainerBackendKind::Docker
            || st.containers.runtime_profiles().iter().any(|profile| {
                profile.backend == crate::services::container::profiles::ProfileBackend::Docker
            }));
    let scanner = async {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut cursor = 0;
        loop {
            ticker.tick().await;
            if !matches!(
                tokio::time::timeout(Duration::from_secs(20), scan(&st, &mut cursor)).await,
                Ok(Ok(()))
            ) {
                tracing::warn!("runtime image scan interrupted; resuming at next tick");
            }
        }
    };
    let consumer = async {
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            if consume(&st).await.is_err() {
                tracing::warn!("runtime image repair queue unavailable");
            }
        }
    };
    tokio::select! {
        _ = shutdown.wait_for(|stopping| *stopping) => {}
        _ = scanner, if active => {}
        _ = consumer, if active => {}
    }
}
