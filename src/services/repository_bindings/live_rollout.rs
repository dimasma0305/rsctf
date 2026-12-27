//! Replace stateless player backends after the importer publishes an immutable
//! digest. Route changes and retirement records commit together. Retrying a
//! partial batch only considers instances still using the previous definition.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use uuid::Uuid;

use super::*;
use crate::services::{
    challenge_lifecycle, challenge_mutations, challenge_workloads as workloads,
    container::{self, ContainerInfo, ContainerSpec},
    player_containers::workload_fence::ensure_publication_definition_current,
    repo_binding_scheduler::RepoScanClaim,
};
use crate::utils::{
    codec::sha256_hex,
    enums::{
        ChallengeReviewStatus, ChallengeType, ContainerStatus, NetworkMode, ParticipationStatus,
    },
    single_flight::{acquire_transaction_advisory_lock, PgAdvisoryLock},
};

const BATCH: usize = 64;

#[derive(sqlx::FromRow)]
struct Running {
    id: Uuid,
    backend: String,
    selected_flag_id: Option<i32>,
    image: String,
    is_proxy: bool,
    participation: Option<i32>,
    team: Option<i32>,
    flag_id: Option<i32>,
    flag: Option<String>,
}

impl Running {
    fn scope(&self, challenge: i32) -> String {
        match self.participation {
            Some(id) => format!("game-container:{id}"),
            None => format!("shared-container:{challenge}"),
        }
    }

    fn operation(&self, fence: &str) -> String {
        let mut descriptor = format!("{}:{}:{fence}", self.id, self.backend);
        if let Some(id) = self.selected_flag_id {
            descriptor.push_str(&format!(":selection:{id}"));
        }
        format!("repository:{}", sha256_hex(descriptor.as_bytes()))
    }
}

/// Snapshot only the previous backend and selected flag row ID while the
/// definition lock is held. If publication fails, the ID has not changed and
/// no replacement is due. A crash after commit leaves durable retry evidence.
pub(crate) async fn stage_flag_rotation(
    pool: &sqlx::PgPool,
    challenge: &game_challenge::Model,
    next: Option<&str>,
) -> AppResult<()> {
    let previous =
        workloads::load_selected_static_flag(pool, challenge.id, challenge.challenge_type).await?;
    if previous.as_deref() == next {
        return Ok(());
    }
    sqlx::query(
        r#"WITH owners AS (
            SELECT container_id FROM "GameInstances" WHERE challenge_id=$1
            UNION SELECT shared_container_id FROM "GameChallenges" WHERE id=$1
        )
        INSERT INTO "RepositoryFlagRollouts"
            (container_id,backend_id,binding_id,challenge_id,previous_flag_id)
        SELECT c.id,c.container_id,g.repo_binding_id,$1,
               (SELECT MIN(id) FROM "FlagContexts" WHERE challenge_id=$1)
          FROM owners JOIN "Containers" c ON c.id=owners.container_id
          JOIN "Games" g ON g.id=$2
         WHERE c.status=$3 AND c.expect_stop_at>clock_timestamp()
        ON CONFLICT (container_id) DO UPDATE
           SET backend_id=EXCLUDED.backend_id,binding_id=EXCLUDED.binding_id,
               challenge_id=EXCLUDED.challenge_id,previous_flag_id=EXCLUDED.previous_flag_id
         WHERE "RepositoryFlagRollouts".backend_id<>EXCLUDED.backend_id"#,
    )
    .bind(challenge.id)
    .bind(challenge.game_id)
    .bind(ContainerStatus::Running as i16)
    .execute(pool)
    .await?;
    Ok(())
}

async fn pending(pool: &sqlx::PgPool, challenge: i32, identity: &str) -> AppResult<Vec<Running>> {
    Ok(sqlx::query_as(
        r#"WITH owners AS (
            SELECT i.container_id, i.participation_id, p.team_id, i.flag_id
              FROM "GameInstances" i JOIN "Participations" p ON p.id=i.participation_id
             WHERE i.challenge_id=$1 AND p.status=$2 AND i.container_id IS NOT NULL
            UNION ALL
            SELECT shared_container_id,NULL,NULL,NULL FROM "GameChallenges" WHERE id=$1
        ), selected AS (
            SELECT MIN(id) AS flag_id FROM "FlagContexts" WHERE challenge_id=$1 AND NOT is_occupied
        )
        SELECT c.id,c.container_id AS backend,c.image,c.is_proxy,
               o.participation_id AS participation,o.team_id AS team,o.flag_id,f.flag,
               selected.flag_id AS selected_flag_id
          FROM owners o JOIN "Containers" c ON c.id=o.container_id
          CROSS JOIN selected
          LEFT JOIN "RepositoryFlagRollouts" rotation ON rotation.container_id=c.id
               AND rotation.backend_id=c.container_id AND rotation.challenge_id=$1
          LEFT JOIN "FlagContexts" f ON f.id=o.flag_id AND f.challenge_id=$1 AND f.is_occupied
         WHERE (c.image<>$3 OR (rotation.container_id IS NOT NULL
                    AND rotation.previous_flag_id IS DISTINCT FROM selected.flag_id))
           AND c.status=$4 AND c.expect_stop_at>clock_timestamp()
         ORDER BY c.id LIMIT $5"#,
    )
    .bind(challenge)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(identity)
    .bind(ContainerStatus::Running as i16)
    .bind((BATCH + 1) as i64)
    .fetch_all(pool)
    .await?)
}

pub(crate) async fn reconcile(
    st: &SharedState,
    claim: &RepoScanClaim,
    game: i32,
    seen: &[i32],
) -> AppResult<usize> {
    let targets: Vec<(i32, String)> = sqlx::query_as(
        r#"SELECT challenge_id,digest FROM "RepositoryRuntimeTargets"
           WHERE binding_id=$1 AND challenge_id=ANY($2)
           UNION
           SELECT r.challenge_id,c.build_image_digest FROM "RepositoryFlagRollouts" r
             JOIN "GameChallenges" c ON c.id=r.challenge_id
            WHERE r.binding_id=$1 AND r.challenge_id=ANY($2)
              AND c.build_image_digest IS NOT NULL ORDER BY challenge_id"#,
    )
    .bind(claim.id)
    .bind(seen)
    .fetch_all(st.pg())
    .await?;
    let mut count = 0;
    for (id, digest) in targets {
        let challenge = challenge_mutations::load_challenge(st, game, id).await?;
        if challenge.is_enabled
            && challenge.review_status == ChallengeReviewStatus::Active
            && !challenge.challenge_type.uses_ad_engine()
            && challenge.workload_spec.is_none()
            && challenge.build_status == ChallengeBuildStatus::Success
            && challenge.build_image_digest.as_deref() == Some(digest.as_str())
        {
            let runtime = workloads::resolve_runtime(st, &challenge)?;
            let rows = pending(st.pg(), id, &runtime.identity).await?;
            for row in rows {
                if count >= BATCH {
                    return Err(AppError::conflict(
                        "More running instances remain. The next scan will continue the rollout.",
                    ));
                }
                replace(st, claim, &challenge, &runtime, &row).await?;
                count += 1;
            }
        }
        sqlx::query(
            r#"DELETE FROM "RepositoryRuntimeTargets"
            WHERE binding_id=$1 AND challenge_id=$2 AND digest=$3"#,
        )
        .bind(claim.id)
        .bind(id)
        .bind(digest)
        .execute(st.pg())
        .await?;
    }
    Ok(count)
}

async fn replace(
    st: &SharedState,
    claim: &RepoScanClaim,
    challenge: &game_challenge::Model,
    runtime: &workloads::ResolvedChallengeRuntime,
    row: &Running,
) -> AppResult<()> {
    let shared = row.participation.is_none();
    if shared != challenge.enable_shared_container {
        return Err(AppError::conflict(
            "Instance sharing changed. The previous owner cannot be reused.",
        ));
    }
    let selected =
        workloads::load_selected_static_flag(st.pg(), challenge.id, challenge.challenge_type)
            .await?;
    let flag = if challenge.challenge_type == ChallengeType::DynamicContainer {
        row.flag
            .clone()
            .ok_or_else(|| AppError::conflict("The instance flag is no longer assigned"))?
    } else {
        selected.clone().unwrap_or_default()
    };
    let proxy = row.is_proxy
        || st
            .containers
            .profile_requires_proxy(challenge.runtime_profile.as_deref())?;
    let network_mode = challenge.network_mode.unwrap_or(NetworkMode::Open);
    let spec = ContainerSpec {
        runtime_profile: challenge.runtime_profile.clone(),
        game_kind: container::game_kind_for_challenge(challenge.challenge_type),
        image: runtime
            .legacy_image
            .clone()
            .ok_or_else(|| AppError::conflict("Missing immutable runtime image"))?,
        memory_limit: challenge.memory_limit.unwrap_or(64),
        cpu_count: challenge.cpu_count.unwrap_or(1),
        storage_limit: container::storage_limit_or_default(challenge.storage_limit),
        expose_port: challenge.expose_port.unwrap_or(80),
        publish_port: true,
        proxy_only: proxy,
        env: row
            .team
            .map(|id| vec![("RSCTF_TEAM_ID".into(), id.to_string())])
            .unwrap_or_default(),
        flag: Some(flag),
        ad_network: None,
        allow_egress: if shared {
            challenge.ad_allow_egress
        } else {
            network_mode == NetworkMode::Open
        },
        control_plane_callback_ports: Vec::new(),
        network_mode,
        operation_id: Some(row.operation(&runtime.publication_fence)),
    };
    let mut guard = PgAdvisoryLock::acquire_provisioning(st.pg(), &row.scope(challenge.id)).await?;
    let tx = guard.transaction_mut();
    verify_owner(tx, claim, challenge, row).await?;
    let next = st.containers.create(spec).await.map_err(|_| {
        AppError::unavailable("Replacement failed to start. The existing instance was retained.")
    })?;
    if next.id.is_empty() || next.id == row.backend {
        return Err(AppError::conflict(
            "The backend did not return a distinct replacement",
        ));
    }
    // Stage a delayed retirement independently. A lost commit acknowledgement
    // must never cause a possibly published replacement to be destroyed.
    sqlx::query(
        r#"INSERT INTO "RepositoryRuntimeRetirements"(backend_id,container_id,created_at)
        VALUES ($1,$2,clock_timestamp()+interval '5 minutes')
        ON CONFLICT (backend_id) DO UPDATE SET created_at=EXCLUDED.created_at
        WHERE "RepositoryRuntimeRetirements".container_id=EXCLUDED.container_id"#,
    )
    .bind(&next.id)
    .bind(row.id)
    .execute(st.pg())
    .await?;
    if !st.containers.is_running(&next.id).await {
        return Err(AppError::unavailable(
            "Replacement is not running yet. The existing instance was retained.",
        ));
    }
    acquire_transaction_advisory_lock(
        tx,
        &workloads::definition_lock_key(challenge.game_id, challenge.id),
    )
    .await?;
    ensure_publication_definition_current(
        tx,
        challenge.game_id,
        challenge.id,
        challenge,
        selected.as_deref(),
    )
    .await?;
    verify_owner(tx, claim, challenge, row).await?;
    publish(tx, row, &next, &runtime.identity, proxy).await?;
    guard.release().await?;
    retire(st, &row.backend).await
}

async fn verify_owner(
    db: &mut sqlx::PgConnection,
    claim: &RepoScanClaim,
    challenge: &game_challenge::Model,
    row: &Running,
) -> AppResult<()> {
    let current: bool = sqlx::query_scalar(
        r#"SELECT EXISTS (
          SELECT 1 FROM "Games" g JOIN "RepoBindings" b ON b.id=g.repo_binding_id
          JOIN "GameChallenges" d ON d.game_id=g.id
          JOIN "Containers" c ON c.id=$6
          WHERE g.id=$1 AND d.id=$2 AND b.id=$3 AND b.scan_lease_owner=$4 AND b.scan_attempt=$5
            AND b.scan_lease_expires_at_utc>clock_timestamp() AND NOT g.deletion_pending
            AND NOT d.deletion_pending AND d.is_enabled AND d.build_image_digest=$7
            AND c.container_id=$8 AND c.status=$9 AND c.expect_stop_at>clock_timestamp()
            AND NOT EXISTS(SELECT 1 FROM "ManagedContainerReapOperations" r WHERE r.container_id=c.id)
            AND NOT EXISTS(SELECT 1 FROM "ChallengeDefinitionTransitions" t WHERE t.challenge_id=d.id)
            AND (($10::int IS NULL AND d.shared_container_id=c.id) OR EXISTS (
              SELECT 1 FROM "GameInstances" i JOIN "Participations" p ON p.id=i.participation_id
               WHERE i.challenge_id=d.id AND i.container_id=c.id AND p.id=$10
                 AND p.team_id=$11 AND p.game_id=g.id AND p.status=$12
                 AND i.flag_id IS NOT DISTINCT FROM $13
            ))
        )"#,
    ).bind(challenge.game_id).bind(challenge.id).bind(claim.id).bind(claim.owner)
      .bind(claim.attempt).bind(row.id).bind(&challenge.build_image_digest)
      .bind(&row.backend).bind(ContainerStatus::Running as i16).bind(row.participation)
      .bind(row.team).bind(ParticipationStatus::Accepted as i16).bind(row.flag_id)
      .fetch_one(db).await?;
    if !current {
        return Err(AppError::conflict(
            "The instance or repository lease changed. Retry the rollout.",
        ));
    }
    Ok(())
}

async fn publish(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    row: &Running,
    next: &ContainerInfo,
    identity: &str,
    proxy: bool,
) -> AppResult<()> {
    let removed = sqlx::query(
        r#"DELETE FROM "RepositoryRuntimeRetirements"
        WHERE backend_id=$1 AND container_id=$2"#,
    )
    .bind(&next.id)
    .bind(row.id)
    .execute(&mut **tx)
    .await?;
    let swapped = sqlx::query(r#"UPDATE "Containers"
           SET container_id=$4,image=$5,ip=$6,port=$7,is_proxy=$8,public_ip=NULL,public_port=NULL
         WHERE id=$1 AND container_id=$2 AND image=$3 AND status=$9 AND expect_stop_at>clock_timestamp()"#)
        .bind(row.id).bind(&row.backend).bind(&row.image).bind(&next.id)
        .bind(identity).bind(&next.ip).bind(next.port).bind(proxy)
        .bind(ContainerStatus::Running as i16).execute(&mut **tx).await?;
    if removed.rows_affected() != 1 || swapped.rows_affected() != 1 {
        return Err(AppError::conflict(
            "The current instance changed during rollout",
        ));
    }
    sqlx::query(r#"DELETE FROM "RepositoryFlagRollouts" WHERE container_id=$1 AND backend_id=$2"#)
        .bind(row.id)
        .bind(&row.backend)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        r#"INSERT INTO "RepositoryRuntimeRetirements"(backend_id,container_id) VALUES ($1,$2)"#,
    )
    .bind(&row.backend)
    .bind(row.id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn retire(st: &SharedState, backend: &str) -> AppResult<()> {
    let mut tx = st.pg().begin().await?;
    let pending = sqlx::query_scalar::<_, String>(
        r#"SELECT backend_id FROM "RepositoryRuntimeRetirements" r
           WHERE backend_id=$1 AND created_at<=clock_timestamp()
             AND NOT EXISTS(SELECT 1 FROM "Containers" WHERE container_id=r.backend_id)
           FOR UPDATE SKIP LOCKED"#,
    )
    .bind(backend)
    .fetch_optional(&mut *tx)
    .await?;
    if pending.is_some() {
        challenge_lifecycle::destroy_after_capture_fence(st, backend).await?;
        sqlx::query(r#"DELETE FROM "RepositoryRuntimeRetirements" WHERE backend_id=$1"#)
            .bind(backend)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn drain(st: &SharedState) -> AppResult<()> {
    let due: Vec<String> = sqlx::query_scalar(
        r#"SELECT backend_id FROM "RepositoryRuntimeRetirements"
            WHERE created_at<=clock_timestamp() ORDER BY created_at,backend_id LIMIT 8"#,
    )
    .fetch_all(st.pg())
    .await?;
    for backend in due {
        if retire(st, &backend).await.is_err() {
            tracing::warn!("repository runtime retirement pending");
            sqlx::query(r#"UPDATE "RepositoryRuntimeRetirements" SET created_at=clock_timestamp()+interval '1 minute' WHERE backend_id=$1"#)
                .bind(backend).execute(st.pg()).await?;
        }
    }
    Ok(())
}
