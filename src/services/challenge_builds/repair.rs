//! A repair preserves the last published runtime until a verified replacement
//! wins the definition fence. Both background and player requests enter here
//! under the same per-destination PostgreSQL session lock.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::*;
use crate::services::challenge_images;
use crate::services::container_policy::ContainerPolicy;
use crate::services::docker_admission::docker_admission;
use crate::services::image_storage;
use crate::utils::single_flight::{PgSessionAdvisoryLock, SingleFlight};
use sqlx::Connection;
use std::time::Duration;

mod queue;
pub(crate) use queue::supervise;
#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Demand,
    Scheduled,
}

const REPAIR_TIMEOUT: Duration = Duration::from_secs(12 * 60);
const MAX_BACKOFF: i32 = 30 * 60;

/// Older versions may have already lost their last successful digest. Let
/// administrators recover those challenges via the ordinary rebuild route.
pub(crate) fn audit_retry_trigger(previous: &str, status: ChallengeBuildStatus) -> &'static str {
    if previous == "RuntimeRepair" && status == ChallengeBuildStatus::Success {
        "RuntimeRepair"
    } else {
        "AutoRetry"
    }
}

#[derive(Clone, Default)]
enum ResultState {
    Ready(String),
    Retry(u64),
    #[default]
    Unavailable,
}

static REPAIRS: std::sync::LazyLock<SingleFlight<ResultState>> =
    std::sync::LazyLock::new(SingleFlight::new);

pub(crate) async fn runtime_ready(
    st: &SharedState,
    challenge: &game_challenge::Model,
    outcome: &BuildOutcome,
) -> bool {
    let Some(image) = outcome.image_digest.as_deref() else {
        return false;
    };
    // The Docker runtime pulls a portable pin on first use after local eviction.
    outcome.status == ChallengeBuildStatus::Success
        && (challenge_images::is_repository_digest(image)
            || (challenge_images::is_local_image_id(image)
                && available(st, challenge, image).await.unwrap_or(false)))
}

pub(crate) async fn restore(
    st: &SharedState,
    challenge: &game_challenge::Model,
    origin: Origin,
) -> AppResult<String> {
    let key = format!(
        "runtime-image-repair:{}:{}",
        challenge.game_id, challenge.id
    );
    let st = st.clone();
    let challenge = challenge.clone();
    let result = REPAIRS
        .run_with_limit(&key, Duration::from_secs(15 * 60), 64, move || async move {
            let outcome = repair_missing_challenge_image(&st, &challenge, origin).await;
            let ready = runtime_ready(&st, &challenge, &outcome).await;
            match outcome.image_digest {
                Some(digest) if ready => ResultState::Ready(digest),
                _ => ResultState::Retry(retry_after(&st, &challenge).await),
            }
        })
        .await;
    let delay = match result {
        ResultState::Ready(digest) => return Ok(digest),
        ResultState::Retry(seconds) => seconds,
        ResultState::Unavailable => 30,
    };
    Err(AppError::retryable_unavailable(
        "The challenge image is temporarily unavailable. Please try again shortly.",
        delay,
    ))
}

fn backoff_seconds(attempt: i32) -> i32 {
    let exponent = attempt.clamp(1, 7) - 1;
    (30 << exponent).min(MAX_BACKOFF)
}

pub(crate) fn has_build_context(challenge: &game_challenge::Model) -> bool {
    challenge
        .original_archive_blob_path
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        && challenge
            .build_context_subdir
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        && challenge
            .container_image
            .as_deref()
            .is_some_and(mutable_destination)
        && challenge.workload_spec.is_none()
}

fn mutable_destination(image: &str) -> bool {
    !image.trim().is_empty()
        && !image.contains('@')
        && !image.contains("://")
        && !challenge_images::is_local_image_id(image)
}

// Only a confirmed 404 or a managed archive with both reserved labels absent
// permits a rebuild. Never take over an image belonging to another owner.
pub(super) fn legacy_image(
    image: &bollard::models::ImageInspect,
    canonical: Option<&str>,
) -> AppResult<bool> {
    let Some(reference) = canonical else {
        return Ok(false);
    };
    challenge_images::validate_image_ownership_labels(
        image,
        &crate::services::container::docker_installation_scope(),
        reference,
        false,
    )
    .map_err(|_| AppError::conflict("Conflicting runtime image ownership"))?;
    Ok(!image
        .config
        .as_ref()
        .and_then(|c| c.labels.as_ref())
        .is_some_and(|labels| labels.contains_key(crate::services::container::IMAGE_SCOPE_LABEL)))
}

async fn needs_repair(docker: &Docker, digest: &str, destination: &str) -> AppResult<bool> {
    let inspected = docker_admission()
        .read("inspect_image", docker.inspect_image(digest.trim()))
        .await?;
    match inspected {
        Ok(image) if challenge_images::inspect_matches_immutable_reference(&image, digest) => {
            legacy_image(&image, canonical_managed_image_tag(destination).as_deref())
        }
        Err(bollard::errors::Error::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(true),
        _ => Err(AppError::unavailable("Runtime image inspection failed")),
    }
}

/// Use the immutable ID for admission. An image without the required pair
/// of labels is never served via a managed archive tag.
pub(crate) async fn available(
    st: &SharedState,
    challenge: &game_challenge::Model,
    digest: &str,
) -> AppResult<bool> {
    if let Some(tag) = challenge
        .container_image
        .as_deref()
        .and_then(canonical_managed_image_tag)
    {
        if challenge.build_context_subdir.is_some()
            && matches!(
                st.containers
                    .profile_backend_kind(challenge.runtime_profile.as_deref()),
                Ok(crate::services::container::ContainerBackendKind::Docker)
            )
        {
            let unavailable = || {
                AppError::container_runtime_unavailable(
                    crate::utils::error::ContainerRuntimePhase::Create,
                )
            };
            let docker = Docker::connect_with_local_defaults().map_err(|_| unavailable())?;
            return needs_repair(&docker, digest, &tag)
                .await
                .map(|missing| !missing)
                .map_err(|_| unavailable());
        }
    }
    st.containers
        .profile_local_image_available(challenge.runtime_profile.as_deref(), digest)
        .await
}

async fn retry_after(st: &SharedState, challenge: &game_challenge::Model) -> u64 {
    let seconds = sqlx::query_scalar::<_, i64>(
        r#"SELECT CEIL(EXTRACT(EPOCH FROM next_retry_at - clock_timestamp()))::bigint
             FROM "ChallengeImageRepairs"
            WHERE challenge_id = $1 AND source_digest = $2 AND next_retry_at IS NOT NULL"#,
    )
    .bind(challenge.id)
    .bind(challenge.build_image_digest.as_deref())
    .fetch_optional(st.pg())
    .await;
    match seconds {
        Ok(Some(seconds)) => seconds.clamp(1, i64::from(MAX_BACKOFF)) as u64,
        _ => 30,
    }
}

#[derive(sqlx::FromRow)]
struct State {
    digest: String,
    attempts: i32,
    due: bool,
    scheduled: bool,
    busy: bool,
}

enum Decision {
    Available(String),
    Rebuild(i32),
    Defer,
}

async fn decide(
    connection: &mut sqlx::PgConnection,
    st: &SharedState,
    challenge: &game_challenge::Model,
    origin: Origin,
) -> AppResult<Decision> {
    if !has_build_context(challenge)
        || challenge_images::runtime_image(st, challenge).is_err()
        || crate::services::challenge_workloads::uses_worker_runtime(st, challenge)
    {
        return Ok(Decision::Defer);
    }
    let state = sqlx::query_as::<_, State>(
        r#"SELECT c.build_image_digest AS digest,
                  COALESCE(r.attempts, 0) AS attempts,
                  COALESCE(r.next_retry_at <= clock_timestamp(), TRUE) AS due,
                  r.next_retry_at IS NOT NULL AS scheduled,
                  EXISTS (SELECT 1 FROM "ControlPlaneResourceLeases"
                           WHERE resource_key = $2 AND lease_expires_at_utc > clock_timestamp()) AS busy
             FROM "GameChallenges" c JOIN "Games" g ON g.id = c.game_id
             LEFT JOIN "ChallengeImageRepairs" r
               ON r.challenge_id = c.id AND r.source_digest = c.build_image_digest
            WHERE c.id = $1 AND c.game_id = $3 AND NOT c.deletion_pending AND NOT g.deletion_pending
              AND c.build_status = 1 AND c.build_image_digest IS NOT NULL
              AND c.runtime_profile IS NOT DISTINCT FROM $4 AND c."Type" = $5
              AND c.workload_spec IS NULL
              AND (c."Type" IN (1,3) OR (c."Type" IN (4,5) AND NOT c.ad_self_hosted
                   AND g.ad_scoring_start_round IS NULL AND g.koth_scoring_start_round IS NULL))"#,
    )
    .bind(challenge.id)
    .bind(build_lock_key(challenge))
    .bind(challenge.game_id)
    .bind(challenge.runtime_profile.as_deref())
    .bind(challenge.challenge_type as i16)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(state) = state else {
        return Ok(Decision::Defer);
    };
    // A peer published while this caller waited. Reload the challenge instead
    // of building or publishing against a snapshot of the old digest.
    if Some(&state.digest) != challenge.build_image_digest.as_ref() {
        return Ok(Decision::Available(state.digest));
    }
    if !challenge_images::is_local_image_id(&state.digest)
        || !state.due
        || state.busy
        || (origin == Origin::Scheduled && !state.scheduled)
    {
        return Ok(Decision::Defer);
    }
    // The operator may have enabled on-demand builds while this scheduled
    // repair waited for the image lock. Explicit starts and retries still run.
    if origin == Origin::Scheduled {
        let policy = ContainerPolicy::load(&mut *connection).await?;
        if image_storage::lazy_build_eligible(&policy, challenge) {
            return Ok(Decision::Defer);
        }
    }
    let attempt = state.attempts.saturating_add(1);
    let destination = challenge.container_image.as_deref().unwrap_or_default();
    let missing = match Docker::connect_with_local_defaults() {
        Ok(docker) => needs_repair(&docker, &state.digest, destination).await,
        Err(_) => Err(AppError::unavailable("Docker unavailable")),
    };
    if let Err(error) = missing {
        let reason = if matches!(error, AppError::Conflict(_)) {
            "Image ownership conflict. Verify the installation and destination labels."
        } else {
            "Docker inspection failed. Check daemon availability and retry."
        };
        record_repair_failure(
            connection,
            challenge,
            &state.digest,
            attempt,
            Utc::now(),
            reason,
        )
        .await?;
        return Ok(Decision::Defer);
    }
    if matches!(missing, Ok(false)) {
        sqlx::query(
            r#"DELETE FROM "ChallengeImageRepairs"
                        WHERE challenge_id = $1 AND source_digest = $2"#,
        )
        .bind(challenge.id)
        .bind(&state.digest)
        .execute(connection)
        .await?;
        return Ok(Decision::Available(state.digest));
    }
    Ok(Decision::Rebuild(attempt))
}

pub(super) async fn run_locked(
    st: &SharedState,
    challenge: &game_challenge::Model,
    origin: Origin,
    lock: &mut PgSessionAdvisoryLock,
) -> (BuildOutcome, Option<build_record::Model>, bool) {
    let attempt = match decide(lock.connection_mut(), st, challenge, origin).await {
        Ok(Decision::Rebuild(attempt)) => attempt,
        Ok(Decision::Available(digest)) => {
            return (
                BuildOutcome {
                    status: ChallengeBuildStatus::Success,
                    log: None,
                    image_digest: Some(digest),
                },
                None,
                false,
            );
        }
        Err(AppError::Conflict(_)) => {
            tracing::warn!(
                challenge = challenge.id,
                "runtime repair blocked by conflicting image ownership"
            );
            return (
                superseded_build_outcome("Conflicting image ownership."),
                None,
                false,
            );
        }
        Ok(Decision::Defer) | Err(_) => {
            return (
                superseded_build_outcome("Runtime image repair deferred."),
                None,
                false,
            );
        }
    };
    let Some(source) = challenge.build_image_digest.as_deref() else {
        return (
            superseded_build_outcome("Missing runtime identity."),
            None,
            false,
        );
    };
    let started = Utc::now();
    let (mut outcome, ownership) = tokio::time::timeout(
        REPAIR_TIMEOUT,
        build_for_publication(st, challenge, BuildIntent::RepairMissingRuntime(origin)),
    )
    .await
    .unwrap_or_else(|_| (superseded_build_outcome("Runtime repair timed out."), None));
    if outcome.status == ChallengeBuildStatus::Success {
        outcome.log = Some("Runtime image rebuilt and verified.".into());
        let published = publish_build_outcome(
            st,
            challenge,
            &BuildFingerprint::from_challenge(challenge),
            &outcome,
            ownership.as_ref(),
            Some(source),
        )
        .await;
        match published {
            Ok(1) => {
                let record =
                    record_build(st, challenge, "RuntimeRepair", attempt, started, &outcome).await;
                return (outcome, record, true);
            }
            Ok(_) => {
                return (
                    superseded_build_outcome("Runtime repair superseded."),
                    None,
                    true,
                )
            }
            Err(_) => outcome = superseded_build_outcome("Runtime repair publication failed."),
        }
    }

    // Build logs may include source, private registries or Docker paths. Keep
    // only a bounded diagnostic in repair state, audit records and telemetry.
    let reason = failure_reason(outcome.log.as_deref().unwrap_or_default());
    let outcome = superseded_build_outcome(reason);
    let record = match record_repair_failure(
        lock.connection_mut(),
        challenge,
        source,
        attempt,
        started,
        reason,
    )
    .await
    {
        Ok(record) => record,
        Err(_) => {
            tracing::error!(
                challenge = challenge.id,
                "runtime repair retry state could not be saved"
            );
            None
        }
    };
    if record.is_some() {
        tracing::warn!(
            game = challenge.game_id,
            challenge = challenge.id,
            attempt,
            retry_seconds = backoff_seconds(attempt),
            reason,
            "runtime image repair failed"
        );
    }
    (outcome, record, true)
}

fn failure_reason(log: &str) -> &'static str {
    use diagnostics::FailureKind;
    let detail = log.to_ascii_lowercase();
    if [
        "docker0",
        "failed to set up container networking",
        "network is unreachable",
        "connection refused",
        "temporary failure in name resolution",
    ]
    .iter()
    .any(|s| detail.contains(s))
    {
        return "Docker network unavailable. Check the bridge and registry connectivity.";
    }
    match log {
        "Runtime repair timed out." => "Runtime repair timed out. Check Docker capacity.",
        "Runtime repair publication failed." => "Runtime repair publication failed.",
        "The built image failed ownership verification." => {
            "Runtime image ownership verification failed."
        }
        _ if log.starts_with("Refusing to replace") => {
            "Image ownership conflict. Verify the installation and destination labels."
        }
        _ if log.starts_with("Docker daemon unreachable") => "Docker daemon unavailable.",
        _ if log.starts_with("The persisted build archive") => "Stored build archive unavailable.",
        _ if log.starts_with("Challenge image push failed") => "Registry push failed.",
        _ if log.starts_with("Could not verify the published image") => {
            "Registry pull verification failed."
        }
        _ => match diagnostics::classify(log) {
            FailureKind::RegistryUnauthorized => "Registry access denied.",
            FailureKind::ManifestMissing => "Base image manifest unavailable.",
            FailureKind::DockerfileError => "Dockerfile rejected.",
            FailureKind::ResourceExhausted => {
                "Build host resources exhausted. Check available disk and memory."
            }
            FailureKind::BuildFailure => "Runtime image build or verification failed.",
        },
    }
}

async fn record_repair_failure(
    connection: &mut sqlx::PgConnection,
    challenge: &game_challenge::Model,
    source: &str,
    attempt: i32,
    started: DateTime<Utc>,
    reason: &str,
) -> AppResult<Option<build_record::Model>> {
    // Keep the short audit + backoff transaction on the connection already
    // holding the image lock. A queued edit or a newer digest wins the race.
    let mut tx = connection.begin().await?;
    let changed = sqlx::query(
        r#"INSERT INTO "ChallengeImageRepairs"
               (challenge_id, source_digest, attempts, last_error, next_retry_at)
           SELECT c.id, c.build_image_digest, $3, $4,
                  clock_timestamp() + make_interval(secs => $5::integer)
             FROM "GameChallenges" c JOIN "Games" g ON g.id = c.game_id
            WHERE c.id = $1 AND c.build_status = 1 AND c.build_image_digest = $2
              AND NOT c.deletion_pending AND NOT g.deletion_pending
              AND c.container_image = $6 AND c.original_archive_blob_path = $7
              AND c.build_context_subdir = $8 AND c.runtime_profile IS NOT DISTINCT FROM $9
              AND c."Type" = $10 AND c.workload_spec IS NULL AND c.game_id = $11
              FOR SHARE OF c
           ON CONFLICT (challenge_id) DO UPDATE SET
              source_digest = EXCLUDED.source_digest, attempts = EXCLUDED.attempts,
              last_error = EXCLUDED.last_error, next_retry_at = EXCLUDED.next_retry_at,
              claimed_until = NULL"#,
    )
    .bind(challenge.id)
    .bind(source)
    .bind(attempt)
    .bind(reason)
    .bind(backoff_seconds(attempt))
    .bind(&challenge.container_image)
    .bind(&challenge.original_archive_blob_path)
    .bind(&challenge.build_context_subdir)
    .bind(&challenge.runtime_profile)
    .bind(challenge.challenge_type as i16)
    .bind(challenge.game_id)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(None);
    }
    let finished = Utc::now();
    let id = sqlx::query_scalar::<_, i32>(
        r#"INSERT INTO "BuildRecords"
             (challenge_id, game_id, challenge_title, enqueued_at_utc, started_at_utc,
              finished_at_utc, trigger, kind, attempt, status, log_tail)
           VALUES ($1, $2, $3, $4, $4, $5, 'RuntimeRepair', 'Challenge', $6, $7, $8)
           RETURNING id"#,
    )
    .bind(challenge.id)
    .bind(challenge.game_id)
    .bind(&challenge.title)
    .bind(started)
    .bind(finished)
    .bind(attempt)
    .bind(ChallengeBuildStatus::Failed as i16)
    .bind(reason)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(build_record::Model {
        id,
        challenge_id: challenge.id,
        game_id: challenge.game_id,
        challenge_title: challenge.title.clone(),
        enqueued_at_utc: started,
        started_at_utc: Some(started),
        finished_at_utc: Some(finished),
        trigger: "RuntimeRepair".into(),
        kind: "Challenge".into(),
        attempt,
        status: ChallengeBuildStatus::Failed,
        digest: None,
        image_ref: None,
        log_tail: Some(reason.to_string()),
    }))
}
