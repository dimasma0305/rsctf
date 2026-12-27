//! Player flag submission, challenge review, and submission status —
//! split from play.rs to keep each file under the 1000-line rule.
use super::*;
use crate::services::static_flags::{ChallengeId, ParticipationId, SubmissionId};

#[path = "submit_observations.rs"]
mod observations;
use observations::{
    load_first_positive_interactions, lock_game_timing_at_grade, lock_submit_scope_at_grade,
};
#[path = "submit_idempotency.rs"]
mod idempotency;
use idempotency::{
    complete_attempt, find_completed_attempt, reserve_attempt, submission_request_fingerprint,
    AttemptReservation,
};
#[path = "submit_review.rs"]
mod review;
pub use review::{review_challenge, status};

const LOAD_GRADING_POLICY_SQL: &str = r#"
    SELECT submission_limit, deadline_utc, disable_blood_bonus, "Type",
           shared_container_id, solve_receipt_mode, variant_mode, flag_solve_mode
      FROM "GameChallenges"
     WHERE id = $1 AND game_id = $2 AND is_enabled AND review_status = $3
"#;

const FINALIZE_SUBMISSION_SQL: &str = r#"
    UPDATE "GameChallenges"
       SET submission_count = submission_count + 1,
           accepted_count   = accepted_count + $2
     WHERE id = $1
       AND game_id = $3
       AND is_enabled
       AND review_status = $4
       AND submission_limit = $5
       AND deadline_utc IS NOT DISTINCT FROM $6
       AND disable_blood_bonus = $7
       AND "Type" = $8
       AND shared_container_id IS NOT DISTINCT FROM $9
       AND solve_receipt_mode = $10
       AND variant_mode = $11
       AND flag_solve_mode = $12
"#;

fn normal_flag_submit_type_allowed(
    challenge_type: i16,
    practice_mode: bool,
    submit_time: DateTime<Utc>,
    game_end: DateTime<Utc>,
) -> bool {
    let uses_jeopardy_scoring = challenge_type == ChallengeType::StaticAttachment as i16
        || challenge_type == ChallengeType::StaticContainer as i16
        || challenge_type == ChallengeType::DynamicAttachment as i16
        || challenge_type == ChallengeType::DynamicContainer as i16;
    if uses_jeopardy_scoring {
        return true;
    }
    let uses_live_engine = challenge_type == ChallengeType::AttackDefense as i16
        || challenge_type == ChallengeType::KingOfTheHill as i16;
    uses_live_engine && practice_mode && submit_time >= game_end
}

fn blood_recognition_eligible(
    submit_time: DateTime<Utc>,
    game_start: DateTime<Utc>,
    game_end: DateTime<Utc>,
    deadline: Option<DateTime<Utc>>,
    permissions: GamePermission,
) -> bool {
    submit_time >= game_start
        && submit_time < game_end
        && deadline.is_none_or(|deadline| submit_time <= deadline)
        && permissions.contains(GamePermission::GET_BLOOD)
        && permissions.contains(GamePermission::GET_SCORE)
}

fn blood_notice_type(
    claimed_first_solve: bool,
    blood_eligible: bool,
    prior: i64,
) -> Option<NoticeType> {
    if !claimed_first_solve || !blood_eligible {
        return None;
    }
    match prior {
        0 => Some(NoticeType::FirstBlood),
        1 => Some(NoticeType::SecondBlood),
        2 => Some(NoticeType::ThirdBlood),
        _ => None,
    }
}

/// Count prior first solves that are eligible to consume a blood slot. Called
/// while the challenge-global advisory lock is held, so two teams solving at the
/// same instant cannot both announce the same tier.
async fn count_blood_eligible_solves(
    connection: &mut sqlx::PgConnection,
    game_id: i32,
    challenge_id: i32,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    deadline: Option<DateTime<Utc>>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        r#"SELECT COUNT(*)::bigint
             FROM (
               SELECT first_solve.participation_id
                 FROM "FirstSolves" first_solve
                 JOIN "Submissions" submission
                   ON submission.id = first_solve.submission_id
                  AND submission.participation_id = first_solve.participation_id
                  AND submission.challenge_id = first_solve.challenge_id
                 JOIN "Participations" participation
                   ON participation.id = first_solve.participation_id
                  AND participation.game_id = $1
                  AND participation.status = $7
                 LEFT JOIN "Divisions" division
                   ON division.id = participation.division_id
                  AND division.game_id = participation.game_id
                 LEFT JOIN "DivisionChallengeConfigs" permission
                   ON permission.division_id = participation.division_id
                  AND permission.challenge_id = first_solve.challenge_id
                WHERE first_solve.challenge_id = $2
                  AND submission.status = $8
                  AND submission.submit_time_utc >= $3
                  AND submission.submit_time_utc < $4
                  AND ($5::timestamptz IS NULL OR submission.submit_time_utc <= $5)
                  AND (
                    participation.division_id IS NULL
                    OR (
                      division.id IS NOT NULL
                      AND (COALESCE(permission.permissions, division.default_permissions, 0) & $6) = $6
                    )
                  )
                ORDER BY submission.submit_time_utc, participation.id
                LIMIT 3
             ) eligible"#,
    )
    .bind(game_id)
    .bind(challenge_id)
    .bind(start)
    .bind(end)
    .bind(deadline)
    .bind(GamePermission::GET_BLOOD | GamePermission::GET_SCORE)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(AnswerResult::Accepted as i16)
    .fetch_one(connection)
    .await
}

/// Claim the one canonical solve row for a participation/challenge. The return
/// value, not the accepted submission status by itself, drives accepted_count.
/// The unique key makes a repeated accepted flag an idempotent no-op.
async fn claim_first_solve(
    connection: &mut sqlx::PgConnection,
    participation_id: i32,
    challenge_id: i32,
    submission_id: i32,
) -> AppResult<bool> {
    sqlx::query_scalar::<_, i32>(
        r#"INSERT INTO "FirstSolves" (participation_id, challenge_id, submission_id)
           VALUES ($1, $2, $3)
           ON CONFLICT (participation_id, challenge_id) DO NOTHING
           RETURNING submission_id"#,
    )
    .bind(participation_id)
    .bind(challenge_id)
    .bind(submission_id)
    .fetch_optional(connection)
    .await
    .map(|claimed| claimed.is_some())
    .map_err(|error| AppError::internal(error.to_string()))
}

/// Authoritative all-team flag snapshot, read on the grading transaction while
/// the challenge flag fence is held. Ordered participation ids make provenance
/// deterministic even if malformed legacy data reused a dynamic flag.
async fn load_challenge_flag_map(
    connection: &mut sqlx::PgConnection,
    challenge_id: i32,
) -> AppResult<BTreeMap<i32, String>> {
    let rows: Vec<(i32, String)> = sqlx::query_as(
        r#"SELECT instance.participation_id, flag.flag
             FROM "GameInstances" instance
             JOIN "FlagContexts" flag ON flag.id = instance.flag_id
            WHERE instance.challenge_id = $1
            ORDER BY instance.participation_id
            FOR SHARE OF instance, flag"#,
    )
    .bind(challenge_id)
    .fetch_all(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(rows.into_iter().collect())
}

/// Grade a per-team flag and, on a wrong/missing own flag, classify a matching
/// foreign flag from the same locked snapshot. Missing an own instance is not a
/// reason to return early: possession of another team's flag is still evidence.
async fn grade_dynamic_answer(
    connection: &mut sqlx::PgConnection,
    participation_id: i32,
    challenge_id: i32,
    answer: &str,
    detect_stolen: bool,
) -> AppResult<(AnswerResult, Option<i32>)> {
    let own_flag: Option<String> = sqlx::query_scalar(
        r#"SELECT flag.flag
             FROM "GameInstances" instance
             JOIN "FlagContexts" flag ON flag.id = instance.flag_id
            WHERE instance.participation_id = $1
              AND instance.challenge_id = $2
            FOR SHARE OF instance, flag"#,
    )
    .bind(participation_id)
    .bind(challenge_id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if own_flag.as_ref().is_some_and(|flag| ct_eq(flag, answer)) {
        return Ok((AnswerResult::Accepted, None));
    }
    if !detect_stolen {
        return Ok((AnswerResult::WrongAnswer, None));
    }

    let flag_map = load_challenge_flag_map(connection, challenge_id).await?;
    let source = flag_map
        .iter()
        .find(|(source_participation_id, flag)| {
            **source_participation_id != participation_id && ct_eq(flag, answer)
        })
        .map(|(source_participation_id, _)| *source_participation_id);
    let result = if source.is_some() {
        AnswerResult::CheatDetected
    } else {
        AnswerResult::WrongAnswer
    };
    Ok((result, source))
}

/// `POST /api/game/{id}/challenges/{challengeId}` — submit a flag.
///
/// RSCTF enqueues the submission onto a channel and a background `FlagChecker`
/// judges it. rsctf has no such worker, so the `VerifyAnswer` logic runs inline:
/// judge against the per-team dynamic flag or the challenge's static flag(s),
/// persist the graded submission, and on accept bump counts + record the
/// FirstSolve/blood order. Returns the new submission id (poll `status/{id}`).
#[allow(clippy::type_complexity)]
pub async fn submit(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((id, challenge_id)): Path<(i32, i32)>,
    headers: axum::http::HeaderMap,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    axum::Json(model): axum::Json<FlagSubmitModel>,
) -> AppResult<RequestResponse<i32>> {
    let answer = model.flag.trim().to_string();
    crate::utils::flag_policy::validate_normal(&answer)
        .map_err(|error| AppError::bad_request(error.to_string()))?;
    if model.attempt_id.is_nil() {
        return Err(AppError::bad_request(
            "A valid submission attempt ID is required",
        ));
    }
    let proof = model.proof.as_deref();
    if proof.is_some_and(|proof| proof.len() > 4096) {
        return Err(AppError::bad_request("Solve receipt is too large"));
    }
    let submit_remote_ip_hash = crate::services::anti_cheat::client_ip(&headers, Some(peer.ip()))
        .and_then(|ip| {
            crate::services::anti_cheat::hash_ip_identity(st.config.as_ref(), &ip)
                .map(|identity| identity.exact)
        });

    // An exact committed replay is a read of the caller's own durable result,
    // not a second submit. Resolve accepted membership without the end-time
    // mutation gate so a response lost at the deadline remains recoverable.
    let ctx = context_info(&st, &user, id, false).await?;
    let request_fingerprint = submission_request_fingerprint(user.id, &answer, proof);
    if ctx.archived {
        if let Some(replay) = find_completed_attempt(
            st.pg(),
            ctx.participation.id,
            challenge_id,
            model.attempt_id,
            &request_fingerprint,
        )
        .await?
        {
            tracing::debug!(
                submission_id = replay.submission_id,
                status = replay.status,
                "recovered post-event idempotent flag submission"
            );
            return Ok(RequestResponse::ok(replay.submission_id));
        }
        return Err(AppError::game_ended());
    }

    let challenge = match load_playable_challenge(&st, id, challenge_id).await {
        Ok(challenge) => challenge,
        Err(error @ AppError::NotFound(_)) => {
            if let Some(replay) = find_completed_attempt(
                st.pg(),
                ctx.participation.id,
                challenge_id,
                model.attempt_id,
                &request_fingerprint,
            )
            .await?
            {
                tracing::debug!(
                    submission_id = replay.submission_id,
                    status = replay.status,
                    "recovered disabled-challenge idempotent flag submission"
                );
                return Ok(RequestResponse::ok(replay.submission_id));
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };

    // Division may restrict viewing/submitting this challenge (RSCTF Submit gate).
    let perm = effective_permission(&st, &ctx.participation, challenge_id).await?;
    if !perm.contains(GamePermission::VIEW_CHALLENGE)
        || !perm.contains(GamePermission::SUBMIT_FLAGS)
    {
        if let Some(replay) = find_completed_attempt(
            st.pg(),
            ctx.participation.id,
            challenge_id,
            model.attempt_id,
            &request_fingerprint,
        )
        .await?
        {
            tracing::debug!(
                submission_id = replay.submission_id,
                status = replay.status,
                "recovered permission-changed idempotent flag submission"
            );
            return Ok(RequestResponse::ok(replay.submission_id));
        }
        return Err(AppError::Forbidden);
    }

    // Resolve the submitting team's name once (reused by the blood notice below).
    let team_name = team::Entity::find_by_id(ctx.participation.team_id)
        .one(&st.db)
        .await?
        .map(|t| t.name)
        .unwrap_or_default();

    // ------ Persist the grade, counters, first solve, and blood notice atomically ------
    // The pair advisory lock serializes one team's attempts at one challenge. The
    // submission-limit count and INSERT therefore share a transaction and cannot be
    // raced by parallel requests. It also makes the FirstSolve claim deterministic.
    let mut transaction = crate::utils::database::begin_sqlx_transaction(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

    if !lock_submit_scope_at_grade(
        &mut transaction,
        user.id,
        &user.security_stamp,
        id,
        ctx.participation.team_id,
        ctx.participation.id,
    )
    .await?
    {
        return Err(AppError::Forbidden);
    }
    sqlx::query("SELECT pg_advisory_xact_lock($1, $2)")
        .bind(ctx.participation.id)
        .bind(challenge_id)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

    match reserve_attempt(
        &mut transaction,
        ctx.participation.id,
        challenge_id,
        model.attempt_id,
        &request_fingerprint,
    )
    .await?
    {
        AttemptReservation::Fresh => {}
        AttemptReservation::Replay(replay) => {
            transaction
                .commit()
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
            tracing::debug!(
                submission_id = replay.submission_id,
                status = replay.status,
                "recovered concurrent idempotent flag submission"
            );
            return Ok(RequestResponse::ok(replay.submission_id));
        }
    }

    // Read the authoritative grading policy after the per-team lock. Deliberately
    // do not lock the challenge row here: the late conditional counter UPDATE is
    // the policy fence, so unrelated teams can judge concurrently and hold the hot
    // row only for the final few statements of a successful transaction.
    let current: Option<(
        i32,
        Option<DateTime<Utc>>,
        bool,
        i16,
        Option<Uuid>,
        i16,
        i16,
        i16,
    )> = sqlx::query_as(LOAD_GRADING_POLICY_SQL)
        .bind(challenge_id)
        .bind(id)
        .bind(ChallengeReviewStatus::Active as i16)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((
        submission_limit,
        current_deadline,
        disable_blood_bonus,
        challenge_type,
        shared_container_id,
        solve_receipt_mode,
        variant_mode,
        flag_solve_mode,
    )) = current
    else {
        return Err(AppError::not_found("Challenge not found"));
    };

    // The cached play context is only an early gate. Hold a shared row lock on the
    // live game timing so practice/deadline/limit decisions cannot mix policies.
    let Some((game_start, game_end, practice_mode, freeze_time, submit_time)) =
        lock_game_timing_at_grade(&mut transaction, id).await?
    else {
        return Err(AppError::not_found("Game not found"));
    };
    if submit_time < game_start {
        return Err(AppError::game_not_started());
    }
    if !practice_mode && submit_time >= game_end {
        return Err(AppError::game_ended());
    }
    if current_deadline.is_some_and(|deadline| submit_time > deadline) && !practice_mode {
        return Err(AppError::bad_request("Challenge deadline has passed"));
    }
    // Live A&D flags belong to `/Ad/Submit`; KotH ownership is checker-driven.
    // Their GameInstance rows exist for service lifecycle, not as a back door into
    // Jeopardy FirstSolves/blood/tie-breaks. The sole normal-submit exception is
    // the documented post-game practice-container fallback.
    if !normal_flag_submit_type_allowed(challenge_type, practice_mode, submit_time, game_end) {
        return Err(AppError::bad_request(
            "This challenge uses its live scoring endpoint",
        ));
    }

    // Re-read permissions after acquiring the submission lock. Cache invalidation
    // handles normal edits; this live read closes the in-flight revoke race and also
    // keeps blood notices aligned with the board's fail-closed policy.
    let live_participation: Option<(i16, Option<i32>)> = sqlx::query_as(
        r#"SELECT status, division_id
             FROM "Participations"
            WHERE id = $1 AND game_id = $2
            FOR SHARE"#,
    )
    .bind(ctx.participation.id)
    .bind(id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let (live_status, live_division_id) =
        live_participation.ok_or_else(|| AppError::bad_request("Participation not accepted"))?;
    if live_status != ParticipationStatus::Accepted as i16 {
        return Err(AppError::bad_request("Participation not accepted"));
    }

    let live_permissions = if let Some(division_id) = live_division_id {
        // Division mutations update the parent and all overrides in one transaction.
        // Holding FOR SHARE on that parent until this submission commits makes the
        // permission snapshot linearizable with a concurrent revoke.
        let stored: Option<i32> = sqlx::query_scalar(
            r#"SELECT COALESCE(permission.permissions, division.default_permissions)
                 FROM "Divisions" division
                 LEFT JOIN "DivisionChallengeConfigs" permission
                   ON permission.division_id = division.id
                  AND permission.challenge_id = $3
                WHERE division.id = $1 AND division.game_id = $2
                FOR SHARE OF division"#,
        )
        .bind(division_id)
        .bind(id)
        .bind(challenge_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        GamePermission(stored.unwrap_or(0))
    } else {
        GamePermission(GamePermission::ALL)
    };
    if !live_permissions.contains(GamePermission::VIEW_CHALLENGE)
        || !live_permissions.contains(GamePermission::SUBMIT_FLAGS)
    {
        return Err(AppError::Forbidden);
    }

    let solve_receipt_mode = match solve_receipt_mode {
        value if value == SolveReceiptMode::Disabled as i16 => SolveReceiptMode::Disabled,
        value if value == SolveReceiptMode::Optional as i16 => SolveReceiptMode::Optional,
        value if value == SolveReceiptMode::Required as i16 => SolveReceiptMode::Required,
        _ => return Err(AppError::internal("invalid solve receipt mode")),
    };
    let receipt = crate::services::event_security::validate_receipt_for_submission(
        &mut transaction,
        &st.config.event_vpn_credential_key,
        proof,
        solve_receipt_mode,
        id,
        challenge_id,
        ctx.participation.id,
        user.id,
        &answer,
    )
    .await?;

    let in_practice_phase = practice_mode && submit_time >= game_end;
    if submission_limit > 0 && !in_practice_phase {
        let attempts: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*)::bigint FROM "Submissions"
                WHERE participation_id = $1 AND challenge_id = $2"#,
        )
        .bind(ctx.participation.id)
        .bind(challenge_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        if attempts >= i64::from(submission_limit) {
            return Err(AppError::bad_request("Submission limit exceeded"));
        }
    }

    // ------ Authoritative grade (mirrors GameInstanceRepository.VerifyAnswer) ------
    // A shared challenge-scoped lock prevents a static FlagContext INSERT (which
    // has no pre-existing row to lock) from slipping between this read and commit.
    // Existing static flags and a dynamic instance/flag pair are row-locked too,
    // so deletes and per-team flag rotation linearize on the same grade.
    crate::utils::scoring::lock_jeopardy_flags_shared(&mut transaction, challenge_id).await?;
    let is_static = challenge_type == ChallengeType::StaticAttachment as i16
        || challenge_type == ChallengeType::StaticContainer as i16;
    if variant_mode == ChallengeVariantMode::Disabled as i16 {
        super::submit_flag_policy::ensure_flag_contexts(&mut transaction, challenge_id).await?;
    }
    let own_instance: Option<(Option<Uuid>, bool, DateTime<Utc>)> = sqlx::query_as(
        r#"SELECT container_id, is_loaded, last_container_operation
             FROM "GameInstances"
            WHERE participation_id = $1 AND challenge_id = $2
            FOR SHARE"#,
    )
    .bind(ctx.participation.id)
    .bind(challenge_id)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let (submit_container_id, container_was_loaded_at_submit, container_last_operation_at_submit) =
        match own_instance {
            Some((container_id, was_loaded, last_operation)) => (
                container_id.or(shared_container_id),
                Some(was_loaded),
                Some(last_operation),
            ),
            None => (shared_container_id, None, None),
        };
    let (first_open_at_submit, first_download_at_submit, first_container_start_at_submit) =
        load_first_positive_interactions(
            &mut transaction,
            id,
            ctx.participation.team_id,
            challenge_id,
            game_start,
            game_end,
            submit_time,
        )
        .await?;
    let mut matched_static_flag = None;
    let (mut result, cheat_source_participation_id) =
        if variant_mode == ChallengeVariantMode::PerParticipation as i16 {
            super::submit_flag_policy::grade_variant_answer(
                &mut transaction,
                id,
                challenge_id,
                ctx.participation.id,
                &answer,
            )
            .await?
        } else if variant_mode == ChallengeVariantMode::Disabled as i16 && is_static {
            matched_static_flag = crate::services::static_flags::grade(
                &mut transaction,
                ChallengeId(challenge_id),
                &answer,
            )
            .await?;
            if matched_static_flag.is_some() {
                (AnswerResult::Accepted, None)
            } else {
                (AnswerResult::WrongAnswer, None)
            }
        } else if variant_mode == ChallengeVariantMode::Disabled as i16 {
            let (grade, source_participation_id) = grade_dynamic_answer(
                &mut transaction,
                ctx.participation.id,
                challenge_id,
                &answer,
                submit_time < game_end,
            )
            .await?;
            (grade, source_participation_id)
        } else {
            return Err(AppError::internal("invalid challenge variant mode"));
        };

    // ------ Stolen-flag (cheat) detection ------
    // Always scan the transactionally locked, authoritative map. In particular,
    // a team without its own instance can still present another team's valid
    // flag; returning early here would erase the strongest evidence we have.
    let cheat_source = if let Some(source_participation_id) = cheat_source_participation_id {
        let source: Option<(i32, String)> = sqlx::query_as(
            r#"SELECT participation.team_id, team.name
                 FROM "Participations" participation
                 JOIN "Teams" team ON team.id = participation.team_id
                WHERE participation.id = $1 AND participation.game_id = $2
                FOR SHARE OF participation, team"#,
        )
        .bind(source_participation_id)
        .bind(id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        match source {
            Some((source_team_id, source_team_name)) => {
                Some((source_participation_id, source_team_id, source_team_name))
            }
            None => {
                result = AnswerResult::WrongAnswer;
                None
            }
        }
    } else {
        None
    };

    if flag_solve_mode == crate::utils::enums::FlagSolveMode::Required as i16 {
        if let Some(flag) = matched_static_flag.as_ref() {
            let progress = crate::services::static_flags::next_progress(
                &mut transaction,
                ParticipationId(ctx.participation.id),
                ChallengeId(challenge_id),
                flag,
            )
            .await?;
            match progress {
                Some(value) if !value.is_complete() => result = AnswerResult::Partial,
                None => matched_static_flag = None, // Already solved, including under an earlier mode.
                Some(_) => {}
            }
        }
    }
    let sub_id: i32 = sqlx::query_scalar(
        r#"INSERT INTO "Submissions"
             (answer, status, submit_time_utc, user_id, team_id,
              participation_id, game_id, challenge_id,
              submit_remote_ip_hash, container_id,
              container_last_operation_at_submit,
              container_was_loaded_at_submit, first_open_at_submit,
              first_download_at_submit, first_container_start_at_submit)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
                   $13, $14, $15)
           RETURNING id"#,
    )
    .bind(&answer)
    .bind(result as i16)
    .bind(submit_time)
    .bind(user.id)
    .bind(ctx.participation.team_id)
    .bind(ctx.participation.id)
    .bind(id)
    .bind(challenge_id)
    .bind(submit_remote_ip_hash.as_deref())
    .bind(submit_container_id)
    .bind(container_last_operation_at_submit)
    .bind(container_was_loaded_at_submit)
    .bind(first_open_at_submit)
    .bind(first_download_at_submit)
    .bind(first_container_start_at_submit)
    .fetch_one(&mut *transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let mut progress_changed = false;
    if flag_solve_mode == crate::utils::enums::FlagSolveMode::Required as i16 {
        if let Some(flag) = matched_static_flag.as_ref() {
            progress_changed = crate::services::static_flags::record(
                &mut transaction,
                ParticipationId(ctx.participation.id),
                ChallengeId(challenge_id),
                SubmissionId(sub_id),
                flag,
            )
            .await?;
        }
    }
    let flag_event_id = crate::services::game_event_feed::insert_flag_submission_on(
        &mut transaction,
        id,
        result,
        &answer,
        &challenge.title,
        sub_id,
        submit_time,
        user.id,
        ctx.participation.team_id,
    )
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let mut committed_event_ids = vec![flag_event_id];

    if let Some(receipt) = receipt {
        crate::services::event_security::consume_receipt(&mut transaction, receipt, sub_id).await?;
    }

    // Canonical stolen-flag provenance is committed with the grade. Unlike the
    // presentation event, this row preserves both participation identities and
    // stable display snapshots, and cannot be updated or deleted afterward.
    if let Some((source_participation_id, source_team_id, source_team_name)) = cheat_source.as_ref()
    {
        let evidence_key = format!("submission:{sub_id}");
        // The database trigger discards this placeholder and builds the v1
        // display snapshot from rows locked in this grading transaction.
        let evidence_payload = serde_json::json!({});
        sqlx::query(
            r#"INSERT INTO "CheatInfo"
                 (game_id, submit_team_id, source_team_id, submission_id,
                  submit_participation_id, source_participation_id, challenge_id,
                  evidence_key, observed_at_utc, evidence_payload, evidence_version)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 1)"#,
        )
        .bind(id)
        .bind(ctx.participation.team_id)
        .bind(*source_team_id)
        .bind(sub_id)
        .bind(ctx.participation.id)
        .bind(*source_participation_id)
        .bind(challenge_id)
        .bind(evidence_key)
        .bind(submit_time)
        .bind(sqlx::types::Json(&evidence_payload))
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

        let values = serde_json::json!([challenge.title, team_name, source_team_name,]);
        let cheat_event_id = crate::services::game_event_feed::insert_cheat_detected_on(
            &mut transaction,
            id,
            &values,
            submit_time,
            user.id,
            ctx.participation.team_id,
        )
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        committed_event_ids.push(cheat_event_id);
    }

    // The submission and its replay intent are one commit. Control may crash at
    // any point afterward; the leased reconciler will resume this exact source.
    let evaluation_is_durable = crate::services::suspicion::enqueue_submission_evaluation(
        &mut transaction,
        sub_id,
        id,
        ctx.participation.id,
        challenge_id,
        submit_time,
    )
    .await?;
    if !evaluation_is_durable {
        return Err(AppError::internal(
            "submission evaluation provenance is inconsistent",
        ));
    }

    let mut notice_to_broadcast: Option<(NoticeType, i32, Json, DateTime<Utc>)> = None;
    let mut claimed_first_solve = false;
    if result == AnswerResult::Accepted {
        let already_solved: bool = sqlx::query_scalar(
            r#"SELECT EXISTS(
                 SELECT 1 FROM "FirstSolves"
                  WHERE participation_id = $1 AND challenge_id = $2
               )"#,
        )
        .bind(ctx.participation.id)
        .bind(challenge_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

        if !already_solved {
            // `disable_blood_bonus` controls score multiplication only. Blood
            // recognition, in-platform notices, and Discord announcements stay
            // available when organizers choose a zero-bonus competition.
            let blood_eligible = blood_recognition_eligible(
                submit_time,
                game_start,
                game_end,
                current_deadline,
                live_permissions,
            );

            // Serialize only the rare first-three eligible solves globally for this
            // challenge. The per-team lock is always acquired first, so lock order is
            // consistent and cannot deadlock between submitters.
            let prior = if blood_eligible {
                let observed = count_blood_eligible_solves(
                    &mut transaction,
                    id,
                    challenge_id,
                    game_start,
                    game_end,
                    current_deadline,
                )
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
                if observed < 3 {
                    sqlx::query("SELECT pg_advisory_xact_lock(0, $1)")
                        .bind(challenge_id)
                        .execute(&mut *transaction)
                        .await
                        .map_err(|error| AppError::internal(error.to_string()))?;
                    count_blood_eligible_solves(
                        &mut transaction,
                        id,
                        challenge_id,
                        game_start,
                        game_end,
                        current_deadline,
                    )
                    .await
                    .map_err(|error| AppError::internal(error.to_string()))?
                } else {
                    observed
                }
            } else {
                3
            };

            claimed_first_solve =
                claim_first_solve(&mut transaction, ctx.participation.id, challenge_id, sub_id)
                    .await?;

            let notice_type = blood_notice_type(claimed_first_solve, blood_eligible, prior);
            let notice_type = if notice_type == Some(NoticeType::FirstBlood)
                && !crate::services::first_blood::claim_solve(
                    &mut transaction,
                    SubmissionId(sub_id),
                )
                .await?
            {
                None
            } else {
                notice_type
            };
            if let Some(notice_type) = notice_type {
                // Allocate the canonical notice id only after the per-game lock.
                // Otherwise a higher id from another challenge can commit and be
                // delivered while its lower-id predecessor remains invisible.
                crate::services::discord_webhook::lock_game_blood_notice_order(
                    &mut transaction,
                    id,
                )
                .await?;
                let values = serde_json::json!([team_name, challenge.title]);
                let publish_time = Utc::now();
                let notice_id: i32 = sqlx::query_scalar(
                    r#"INSERT INTO "GameNotices"
                         (game_id, "Type", "values", publish_time_utc)
                       VALUES ($1, $2, $3, $4)
                       RETURNING id"#,
                )
                .bind(id)
                .bind(notice_type as i16)
                .bind(sqlx::types::Json(&values))
                .bind(publish_time)
                .fetch_one(&mut *transaction)
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
                crate::services::discord_webhook::enqueue_blood_notice(
                    &mut transaction,
                    notice_id,
                    id,
                    publish_time,
                )
                .await?;
                notice_to_broadcast = Some((notice_type, notice_id, values, publish_time));
            }
        }
    }

    // Finalize against exactly the challenge policy used for authorization and
    // grading. If an organizer committed a deadline/limit/blood/type/visibility
    // edit while this transaction was in flight, the predicate matches no row and
    // the whole submission (including a tentative FirstSolve/notice) rolls back.
    // This is intentionally the first write lock on GameChallenges and is placed
    // immediately before commit to avoid serializing the longer grading path.
    let accepted_inc = i32::from(claimed_first_solve);
    let counter_update = sqlx::query(FINALIZE_SUBMISSION_SQL)
        .bind(challenge_id)
        .bind(accepted_inc)
        .bind(id)
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(submission_limit)
        .bind(current_deadline)
        .bind(disable_blood_bonus)
        .bind(challenge_type)
        .bind(shared_container_id)
        .bind(solve_receipt_mode as i16)
        .bind(variant_mode)
        .bind(flag_solve_mode)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if counter_update.rows_affected() != 1 {
        return Err(AppError::bad_request(
            "Challenge policy changed; please submit again",
        ));
    }

    complete_attempt(
        &mut transaction,
        ctx.participation.id,
        challenge_id,
        model.attempt_id,
        &request_fingerprint,
        sub_id,
    )
    .await?;

    transaction
        .commit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    crate::services::feed_publication::enqueue_submission(&st, id, sub_id, committed_event_ids);

    let broadcast_now = Utc::now();
    let refresh_is_safe =
        super::scoreboard_refresh_is_publicly_safe(freeze_time, game_end, broadcast_now);
    if claimed_first_solve || progress_changed {
        super::invalidate_standard_scoreboard(&st, id).await;
        if refresh_is_safe {
            super::publish_scoreboard_changed(&st, id, "jeopardy");
        }
    }

    if let Some((notice_type, notice_id, values, publish_time)) = notice_to_broadcast {
        let in_freeze =
            freeze_time.is_some_and(|freeze| broadcast_now >= freeze && broadcast_now < game_end);
        if !in_freeze {
            st.publish_event(
                "ReceivedGameNotice",
                Some(id),
                serde_json::json!({
                    "type": notice_type,
                    "values": values,
                    "id": notice_id,
                    "time": publish_time,
                })
                .to_string(),
            );
        }
    }

    Ok(RequestResponse::ok(sub_id))
}

#[cfg(test)]
mod tests;
