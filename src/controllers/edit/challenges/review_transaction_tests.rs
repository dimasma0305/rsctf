//! Keep an independent observer so the writer's one-connection budget is real.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::services::ad::reset_fixture::runtime_state;
use crate::services::ad::scoring::test_fixture::{ad_scoring_fixture, AdScoringFixture};
use crate::services::ad_engine::acquire_ad_game_lock;
use crate::services::challenge_workloads::{acquire_runtime_transition_lock, definition_lock_key};
use crate::services::container::NoopContainerManager;
use crate::services::git_sync::tombstone_missing_challenges;
use crate::utils::single_flight::PgAdvisoryLock;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tokio::time::{timeout, Duration};

const DEADLINE: Duration = Duration::from_secs(5);

struct ReviewFixture {
    observer: AdScoringFixture,
    state: SharedState,
    actor: CurrentUser,
    game: i32,
    id: i32,
}

impl ReviewFixture {
    async fn new() -> Self {
        let observer = ad_scoring_fixture().await;
        let actor = CurrentUser {
            id: Uuid::from_u128(0x11),
            role: Role::Admin,
            name: "fixture-one".into(),
            security_stamp: "fixture".into(),
        };
        sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1, security_stamp=$2 WHERE id=$3"#)
            .bind(actor.role as i16)
            .bind(&actor.security_stamp)
            .bind(actor.id)
            .execute(&observer.pool)
            .await
            .unwrap();
        // Advisory keys are database-wide even for independent test schemas.
        let game = 3_000_000 + (Uuid::new_v4().as_u128() % 1_000_000_000) as i32;
        sqlx::query(r#"INSERT INTO "Games"
            (id, title, public_key, private_key, hidden, practice_mode, summary, content,
             accept_without_review, allow_user_submissions, writeup_required,
             team_member_count_limit, container_count_limit, start_time_utc, end_time_utc,
             writeup_deadline, writeup_note, blood_bonus_value, ad_allow_snapshot_download, ad_scoring_paused)
            VALUES ($1, 'Review', '', '', TRUE, TRUE, '', '', TRUE, FALSE, FALSE, 0, 3,
                now() + interval '1 hour', now() + interval '2 hours', now(), '', 0, TRUE, FALSE)"#)
            .bind(game).execute(&observer.pool).await.unwrap();
        let challenge = mutation_sql::insert_challenge_locked(
            &mut observer.pool.acquire().await.unwrap(),
            game,
            &serde_json::from_value(
                serde_json::json!({"title":"Review", "type":"StaticAttachment"}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
        let id = challenge.id;
        sqlx::query(r#"UPDATE "GameChallenges" SET review_status=$1 WHERE id=$2"#)
            .bind(ChallengeReviewStatus::Pending as i16)
            .bind(id)
            .execute(&observer.pool)
            .await
            .unwrap();
        let writer = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(2))
            .connect_with((*observer.pool.connect_options()).clone())
            .await
            .unwrap();
        let state = runtime_state(&writer, Arc::new(NoopContainerManager));
        Self {
            observer,
            state,
            actor,
            game,
            id,
        }
    }

    async fn approve(&self) -> AppResult<MessageResponse> {
        timeout(
            DEADLINE,
            approve_challenge(
                State(self.state.clone()),
                self.actor.clone(),
                Path((self.game, self.id)),
            ),
        )
        .await
        .unwrap()
    }

    async fn assert_review(&self, status: ChallengeReviewStatus) {
        let row: (String, i16) = timeout(
            DEADLINE,
            sqlx::query_as(
                r#"SELECT c.title, c.review_status FROM "GameChallenges" c
                JOIN "Games" g ON g.id=c.game_id WHERE c.id=$1 AND g.id=$2"#,
            )
            .bind(self.id)
            .bind(self.game)
            .fetch_one(&self.observer.pool),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(row, ("Review".to_owned(), status as i16));
    }

    async fn cleanup(self) {
        self.state.pg().close().await;
        self.observer.cleanup().await;
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn review_and_review_cleanup_share_the_transition_checkout() {
    let f = ReviewFixture::new().await;
    f.approve().await.unwrap();
    f.assert_review(ChallengeReviewStatus::Active).await;
    timeout(
        DEADLINE,
        reject_challenge(
            State(f.state.clone()),
            f.actor.clone(),
            Path((f.game, f.id)),
            Json(RejectChallengeModel {
                note: Some("Revise".into()),
            }),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    f.assert_review(ChallengeReviewStatus::Rejected).await;

    let mut transition = acquire_runtime_transition_lock(f.state.pg(), f.id)
        .await
        .unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(transition.connection_mut())
        .await
        .unwrap();
    let gc = PgAdvisoryLock::acquire(&f.observer.pool, "checker-artifacts:publication-gc")
        .await
        .unwrap();
    assert!(matches!(
        timeout(
            DEADLINE,
            review_transaction(&f.state, &f.actor, &mut transition, f.game, f.id, true)
        )
        .await
        .unwrap(),
        Err(AppError::RetryableUnavailable { .. })
    ));
    gc.release().await.unwrap();
    let (mut control, _) =
        review_transaction(&f.state, &f.actor, &mut transition, f.game, f.id, true)
            .await
            .unwrap();
    let active: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut **control.transaction_mut())
        .await
        .unwrap();
    assert_eq!(active, pid);
    control.release().await.unwrap();
    // A build can outlive the reviewer's authority. Reentry must check again.
    sqlx::query(r#"UPDATE "AspNetUsers" SET security_stamp='changed' WHERE id=$1"#)
        .bind(f.actor.id)
        .execute(&f.observer.pool)
        .await
        .unwrap();
    assert!(matches!(
        review_transaction(&f.state, &f.actor, &mut transition, f.game, f.id, false).await,
        Err(AppError::Forbidden)
    ));
    transition.release().await.unwrap();
    f.assert_review(ChallengeReviewStatus::Rejected).await;
    f.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn organizer_control_holds_membership_and_denies_removed_manager() {
    use crate::services::game_authorization::organizer_control;
    let f = ReviewFixture::new().await;
    let mut manager = f.actor.clone();
    manager.role = Role::User;
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1 WHERE id=$2"#)
        .bind(manager.role as i16)
        .bind(manager.id)
        .execute(&f.observer.pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "GameManagers"(game_id,user_id) VALUES($1,$2)"#)
        .bind(f.game)
        .bind(manager.id)
        .execute(&f.observer.pool)
        .await
        .unwrap();
    assert!(matches!(
        organizer_control(&f.state, &f.actor, f.game, None).await,
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        organizer_control(&f.state, &manager, f.observer.game_id, None).await,
        Err(AppError::Forbidden)
    ));
    let owner = organizer_control(&f.state, &manager, f.game, None)
        .await
        .unwrap();
    let error = sqlx::query(
        r#"SELECT user_id FROM "GameManagers" WHERE game_id=$1 AND user_id=$2 FOR UPDATE NOWAIT"#,
    )
    .bind(f.game)
    .bind(manager.id)
    .execute(&f.observer.pool)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("55P03")
    );
    owner.release().await.unwrap();
    sqlx::query(r#"DELETE FROM "GameManagers" WHERE game_id=$1 AND user_id=$2"#)
        .bind(f.game)
        .bind(manager.id)
        .execute(&f.observer.pool)
        .await
        .unwrap();
    assert!(matches!(
        organizer_control(&f.state, &manager, f.game, None).await,
        Err(AppError::Forbidden)
    ));
    f.assert_review(ChallengeReviewStatus::Pending).await;
    f.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn game_control_cancellation_and_commit_failure_release_the_transition() {
    let f = ReviewFixture::new().await;
    let (ready, held) = tokio::sync::oneshot::channel();
    let (state, actor, game, id) = (f.state.clone(), f.actor.clone(), f.game, f.id);
    let writer = tokio::spawn(async move {
        let mut transition = acquire_runtime_transition_lock(state.pg(), id)
            .await
            .unwrap();
        let (mut control, _) = review_transaction(&state, &actor, &mut transition, game, id, false)
            .await
            .unwrap();
        sqlx::query(r#"UPDATE "GameChallenges" SET title='uncommitted' WHERE id=$1"#)
            .bind(id)
            .execute(&mut **control.transaction_mut())
            .await
            .unwrap();
        ready.send(()).unwrap();
        std::future::pending::<()>().await;
        control.release().await.unwrap();
    });
    timeout(DEADLINE, held).await.unwrap().unwrap();
    f.assert_review(ChallengeReviewStatus::Pending).await;
    assert!(matches!(
        acquire_ad_game_lock(&f.state.db, game).await,
        Err(AppError::RetryableUnavailable { .. })
    ));
    writer.abort();
    assert!(writer.await.unwrap_err().is_cancelled());

    // Wait for server-side session disconnect before injecting a commit failure.
    timeout(DEADLINE, acquire_runtime_transition_lock(f.state.pg(), id))
        .await
        .unwrap()
        .unwrap()
        .release()
        .await
        .unwrap();
    f.assert_review(ChallengeReviewStatus::Pending).await;
    sqlx::raw_sql(
        r#"
        CREATE FUNCTION reject_review() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN RAISE EXCEPTION 'injected review commit failure'; END $$;
        CREATE CONSTRAINT TRIGGER reject_review AFTER UPDATE ON "GameChallenges"
        DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
        WHEN (OLD.review_status IS DISTINCT FROM NEW.review_status)
        EXECUTE FUNCTION reject_review();
    "#,
    )
    .execute(&f.observer.pool)
    .await
    .unwrap();
    assert!(matches!(f.approve().await, Err(AppError::Internal(_))));
    f.assert_review(ChallengeReviewStatus::Pending).await;
    sqlx::query(r#"DROP TRIGGER reject_review ON "GameChallenges""#)
        .execute(&f.observer.pool)
        .await
        .unwrap();
    f.approve().await.unwrap();
    f.assert_review(ChallengeReviewStatus::Active).await;
    f.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn repository_removal_uses_its_control_transaction_and_rolls_back_with_it() {
    let f = ReviewFixture::new().await;
    for busy in [true, false] {
        let holder = if busy {
            Some(
                PgAdvisoryLock::acquire(&f.observer.pool, &definition_lock_key(f.game, f.id))
                    .await
                    .unwrap(),
            )
        } else {
            None
        };
        let mut control = acquire_ad_game_lock(&f.state.db, f.game).await.unwrap();
        // A second transaction would not see this uncommitted repository path.
        sqlx::query(
            r#"UPDATE "GameChallenges"
            SET is_enabled=TRUE, review_status=$1, source_yaml_path='review/challenge.yaml'
            WHERE id=$2"#,
        )
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(f.id)
        .execute(&mut **control.transaction_mut())
        .await
        .unwrap();
        let result = timeout(
            DEADLINE,
            tombstone_missing_challenges(f.state.cache.as_ref(), control, &[]),
        )
        .await
        .unwrap();
        if let Some(holder) = holder {
            assert!(matches!(result, Err(AppError::Conflict(_))));
            holder.release().await.unwrap();
            f.assert_review(ChallengeReviewStatus::Pending).await;
        } else {
            assert_eq!(result.unwrap(), vec![f.id]);
            f.assert_review(ChallengeReviewStatus::Active).await;
        }
        let row: (bool, bool) = sqlx::query_as(
            r#"SELECT is_enabled, source_yaml_path IS NOT NULL
            FROM "GameChallenges" WHERE id=$1"#,
        )
        .bind(f.id)
        .fetch_one(&f.observer.pool)
        .await
        .unwrap();
        assert_eq!(row, (false, !busy));
    }
    f.cleanup().await;
}
