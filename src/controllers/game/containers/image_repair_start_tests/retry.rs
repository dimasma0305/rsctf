//! Exercise a real Docker build failure without changing the stored challenge archive.
use super::*;
use crate::services::challenge_builds::repair::tests::{reconcile_once, refresh_base};
use crate::services::challenge_builds::repair::{restore, Origin};
use crate::services::{challenge_builds, challenge_images};
use bollard::errors::Error;
use bollard::image::TagImageOptions;
use bollard::Docker;

pub(super) fn base_alias(tag: &str) -> String {
    // The unique alias resolves locally while present. Once removed, BuildKit
    // can only try the daemon's loopback address, never an external registry.
    format!("127.0.0.1:1/{tag}")
}

pub(super) async fn tag_base(docker: &Docker, base: &str, alias: &str) {
    docker
        .tag_image(
            base,
            Some(TagImageOptions {
                repo: alias,
                tag: "",
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        docker.inspect_image(alias).await.unwrap().id,
        docker.inspect_image(base).await.unwrap().id
    );
}

pub(super) async fn assert_custom_tag_preserved(
    st: &SharedState,
    docker: &Docker,
    challenge: &game_challenge::Model,
    base: &str,
) {
    let tag = challenge.container_image.as_deref().unwrap();
    tag_base(docker, base, tag).await;
    let result = restore(st, challenge, Origin::Demand).await;
    assert!(matches!(result, Err(AppError::RetryableUnavailable { .. })));
    assert_eq!(
        docker.inspect_image(tag).await.unwrap().id,
        docker.inspect_image(base).await.unwrap().id
    );
    docker.remove_image(tag, None, None).await.unwrap();
    let reason: String = sqlx::query_scalar(
        r#"UPDATE "ChallengeImageRepairs" SET next_retry_at = now()
           WHERE challenge_id = $1 RETURNING last_error"#,
    )
    .bind(challenge.id)
    .fetch_one(st.pg())
    .await
    .unwrap();
    assert!(reason.contains("ownership conflict"));
}

async fn assert_managed_image(docker: &Docker, tag: &str, digest: &str) {
    let inspected = docker.inspect_image(tag).await.unwrap();
    assert_eq!(inspected.id.as_deref(), Some(digest));
    challenge_images::validate_image_ownership_labels(
        &inspected,
        &crate::services::container::docker_installation_scope(),
        &challenge_builds::canonical_managed_image_tag(tag).unwrap(),
        true,
    )
    .unwrap();
}

async fn assert_backoff(st: &SharedState, challenge: &game_challenge::Model, digest: &str) {
    let current = load_playable_challenge(st, challenge.game_id, challenge.id)
        .await
        .unwrap();
    assert_eq!(current.build_status, ChallengeBuildStatus::Success);
    assert_eq!(current.build_image_digest.as_deref(), Some(digest));
    assert_eq!(
        current.original_archive_blob_path,
        challenge.original_archive_blob_path
    );
    let state: (i32, bool, bool) = sqlx::query_as(
        r#"SELECT attempts, next_retry_at > clock_timestamp(), length(last_error) > 0
             FROM "ChallengeImageRepairs" WHERE challenge_id = $1"#,
    )
    .bind(challenge.id)
    .fetch_one(st.pg())
    .await
    .unwrap();
    assert_eq!(state, (1, true, true));
    let operations: i64 = sqlx::query_scalar(
        r#"SELECT count(*) FROM "PlayerContainerOperations" WHERE challenge_id = $1"#,
    )
    .bind(challenge.id)
    .fetch_one(st.pg())
    .await
    .unwrap();
    assert_eq!(
        operations, 0,
        "image recovery must precede player admission"
    );
}

async fn migrate_legacy_once(
    st: &SharedState,
    docker: &Docker,
    challenge: &game_challenge::Model,
    base: &str,
) -> (String, i32) {
    let tag = challenge.container_image.as_deref().unwrap();
    let legacy = docker.inspect_image(base).await.unwrap().id.unwrap();
    tag_base(docker, base, tag).await;
    // Even a tag in the managed namespace is not an ownership proof.
    let (rejected, _) = challenge_builds::run_challenge_build(st, challenge, "Manual", 1).await;
    assert_eq!(rejected.status, ChallengeBuildStatus::Failed);
    assert_eq!(
        docker.inspect_image(tag).await.unwrap().id.as_deref(),
        Some(legacy.as_str())
    );
    sqlx::query(
        r#"INSERT INTO "BuildImageOwnerships"
        (installation_scope, canonical_ref, image_id, updated_at_utc)
        VALUES ($1,$2,$3,clock_timestamp())"#,
    )
    .bind(crate::services::container::docker_installation_scope())
    .bind(challenge_builds::canonical_managed_image_tag(tag).unwrap())
    .bind(&legacy)
    .execute(st.pg())
    .await
    .unwrap();
    sqlx::query(
        r#"UPDATE "GameChallenges" SET build_status = 1, build_image_digest = $2 WHERE id = $1"#,
    )
    .bind(challenge.id)
    .bind(&legacy)
    .execute(st.pg())
    .await
    .unwrap();

    // The first pass rebuilds the unlabelled legacy image. A second pass
    // must find the published image healthy without a player request.
    reconcile_once(st).await;
    reconcile_once(st).await;
    let rows: Vec<(i32, String)> = sqlx::query_as(
        r#"SELECT b.id, c.build_image_digest FROM "BuildRecords" b
             JOIN "GameChallenges" c ON c.id = b.challenge_id
            WHERE c.id = $1 AND b.trigger = 'RuntimeRepair' AND b.status = 1
              AND c.build_status = 1 AND c.build_image_digest = b.digest
              AND (SELECT count(*) FROM "BuildRecords" WHERE challenge_id = c.id AND trigger='RuntimeRepair') = 1"#,
    )
    .bind(challenge.id)
    .fetch_all(st.pg())
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    let (record_id, original) = &rows[0];
    assert_ne!(original, &legacy);
    assert_managed_image(docker, tag, original).await;
    (original.clone(), *record_id)
}

pub(super) async fn after_failure(
    st: &SharedState,
    docker: &Docker,
    actor: &CurrentUser,
    headers: HeaderMap,
    challenge: &game_challenge::Model,
    base: &str,
) -> AppResult<RequestResponse<ContainerInfoModel>> {
    let tag = challenge.container_image.as_deref().unwrap();
    let alias = base_alias(tag);
    tag_base(docker, base, &alias).await;
    let (original, migration_id) = migrate_legacy_once(st, docker, challenge, base).await;
    docker.remove_image(&alias, None, None).await.unwrap();
    docker.remove_image(tag, None, None).await.unwrap();
    assert!(matches!(
        docker.inspect_image(&original).await,
        Err(Error::DockerResponseServerError {
            status_code: 404,
            ..
        })
    ));

    // A missing managed image must stay absent until someone requests it,
    // including when the optional storage cleanup supervisor is disabled.
    set_on_demand(st.pg(), true).await;
    reconcile_once(st).await;
    let untouched: bool = sqlx::query_scalar(
        r#"SELECT NOT EXISTS (SELECT 1 FROM "ChallengeImageRepairs" WHERE challenge_id = $1)
              AND NOT EXISTS (SELECT 1 FROM "BuildRecords" WHERE challenge_id = $1 AND id > $2)"#,
    )
    .bind(challenge.id)
    .bind(migration_id)
    .fetch_one(st.pg())
    .await
    .unwrap();
    assert!(untouched);

    let start = || {
        create_container(
            State(st.clone()),
            actor.clone(),
            headers.clone(),
            Path((challenge.game_id, challenge.id)),
        )
    };
    // With the FROM alias missing, the first repair must fail. An immediate
    // request must see the same backoff without executing another build.
    for _ in 0..2 {
        assert!(matches!(
            start().await,
            Err(AppError::RetryableUnavailable { retry_after, .. }) if retry_after > 0
        ));
        assert_backoff(st, challenge, &original).await;
    }
    sqlx::query(
        r#"UPDATE "ChallengeImageRepairs"
              SET next_retry_at = clock_timestamp() - interval '1 second'
            WHERE challenge_id = $1"#,
    )
    .bind(challenge.id)
    .execute(st.pg())
    .await
    .unwrap();

    // Refresh a harmless label on the base so the new image must have a
    // different immutable ID even with a fully warm build cache.
    refresh_base(docker, base, &alias).await;
    reconcile_once(st).await;
    // Simulate a scheduled caller that claimed the now-due retry before
    // on-demand mode took effect. The final check under the lock must win.
    let current = load_playable_challenge(st, challenge.game_id, challenge.id).await?;
    let scheduled = restore(st, &current, Origin::Scheduled).await;
    assert!(matches!(
        scheduled,
        Err(AppError::RetryableUnavailable { .. })
    ));
    assert!(matches!(
        docker.inspect_image(tag).await,
        Err(Error::DockerResponseServerError {
            status_code: 404,
            ..
        })
    ));

    // Restore eager mode to exercise the original race between a due repair
    // and three player starts. All four must share one successful rebuild.
    set_on_demand(st.pg(), false).await;
    let (first, second, third, ()) = tokio::join!(start(), start(), start(), reconcile_once(st));
    docker.remove_image(&alias, None, None).await.unwrap();
    // Image recovery coalesces all three callers. The separate operation
    // admission gate deliberately uses a nonblocking PostgreSQL lock, so
    // concurrent followers may be asked to replay the exact request.
    let mut accepted = Vec::new();
    for result in [first, second, third] {
        match result {
            Ok(response) => accepted.push(response),
            Err(AppError::RetryableUnavailable { title, retry_after })
                if retry_after > 0
                    && matches!(
                        title.as_str(),
                        "Container operation admission is busy"
                            | "Container lifecycle reconciliation is busy"
                    ) => {}
            Err(error) => return Err(error),
        }
    }
    let first = accepted
        .pop()
        .expect("one launch must succeed without retry");
    assert!(accepted
        .iter()
        .all(|response| response.data.id == first.data.id));
    assert_eq!(first.data.id, start().await?.data.id);
    assert_eq!(first.data.status, ContainerStatus::Running);
    let repaired = load_playable_challenge(st, challenge.game_id, challenge.id).await?;
    assert_eq!(repaired.build_status, ChallengeBuildStatus::Success);
    let digest = repaired.build_image_digest.unwrap();
    assert_ne!(digest, original);
    assert_managed_image(docker, tag, &digest).await;
    let attempts: Vec<(i32, i16, Option<String>)> = sqlx::query_as(
        r#"SELECT attempt, status, digest FROM "BuildRecords"
            WHERE challenge_id = $1 AND trigger = 'RuntimeRepair' AND id > $2 ORDER BY id LIMIT 3"#,
    )
    .bind(challenge.id)
    .bind(migration_id)
    .fetch_all(st.pg())
    .await
    .unwrap();
    assert_eq!(
        attempts,
        [
            (1, ChallengeBuildStatus::Failed as i16, None),
            (
                2,
                ChallengeBuildStatus::Success as i16,
                Some(digest.clone())
            ),
        ]
    );
    let pending: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM "ChallengeImageRepairs" WHERE challenge_id = $1)"#,
    )
    .bind(challenge.id)
    .fetch_one(st.pg())
    .await
    .unwrap();
    assert!(!pending);
    let published: Vec<(String, String)> = sqlx::query_as(
        r#"SELECT c.id::text, c.container_id FROM "Containers" c
             JOIN "GameInstances" i ON i.container_id = c.id
            WHERE i.challenge_id = $1 LIMIT 2"#,
    )
    .bind(challenge.id)
    .fetch_all(st.pg())
    .await
    .unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].0, first.data.id);
    let live = docker
        .inspect_container(&published[0].1, None)
        .await
        .unwrap();
    assert_eq!(live.image.as_deref(), Some(digest.as_str()));
    assert_eq!(live.state.unwrap().running, Some(true));
    Ok(first)
}
