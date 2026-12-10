use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use rsctf_worker_protocol::{
    ControlMessage, EnsureAbsent, EnsureWorkload, ValidatedWorkloadSpec, WorkloadFence,
};
use tokio::sync::watch;
use uuid::Uuid;

use super::{WorkerError, WorkerRegistry, WorkerResult, WorkerService};
use crate::services::worker_store::{DueWorkload, WorkerStore, WorkloadDesiredState};

const RECONCILE_INTERVAL: Duration = Duration::from_millis(500);
const DISPATCH_RETRY: Duration = Duration::from_secs(2);
const ORPHAN_SCAN_INTERVAL: Duration = Duration::from_secs(30);
const ORPHAN_GRACE: Duration = Duration::from_secs(5 * 60);
const TERMINAL_SCAN_INTERVAL: Duration = Duration::from_secs(60);
const TERMINAL_RETENTION: Duration = Duration::from_secs(24 * 60 * 60);
const COMMAND_TIMEOUT_MS: u64 = 60_000;
const BATCH_SIZE: i64 = 256;
const MAINTENANCE_BATCH_SIZE: i64 = 1_000;
const MAX_MAINTENANCE_BATCHES: usize = 4;

/// Start the durable desired/observed-state reconciler on the singleton
/// network owner. The registry suppresses an already-running lifecycle command;
/// assignment and generation fences make a retry after its deadline safe.
pub fn start_reconciler(
    store: WorkerStore,
    service: Arc<WorkerService>,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(RECONCILE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut orphan_scan = tokio::time::interval(ORPHAN_SCAN_INTERVAL);
        orphan_scan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut terminal_scan = tokio::time::interval(TERMINAL_SCAN_INTERVAL);
        terminal_scan.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => {
                    expire_sessions(&store, &service).await;
                    reconcile_batch(&store, &service).await;
                }
                _ = orphan_scan.tick() => {
                    fence_orphaned_containers(&store).await;
                }
                _ = terminal_scan.tick() => {
                    prune_terminal_workloads(&store).await;
                }
            }
        }
    })
}

async fn prune_terminal_workloads(store: &WorkerStore) {
    let completed_before = Utc::now()
        - chrono::Duration::from_std(TERMINAL_RETENTION)
            .expect("worker terminal retention duration fits chrono");
    let mut deleted = 0_usize;
    for _ in 0..MAX_MAINTENANCE_BATCHES {
        match store
            .delete_terminal_workloads(completed_before, MAINTENANCE_BATCH_SIZE)
            .await
        {
            Ok(batch) => {
                deleted += batch.len();
                if batch.len() < MAINTENANCE_BATCH_SIZE as usize {
                    break;
                }
            }
            Err(error) => {
                tracing::warn!(%error, "worker terminal workload cleanup failed");
                return;
            }
        }
    }
    if deleted > 0 {
        tracing::info!(deleted, "pruned terminal worker workload history");
    }
    if let Err(error) = store
        .delete_expired_enrollment_operations(completed_before, MAINTENANCE_BATCH_SIZE)
        .await
    {
        tracing::warn!(%error, "worker enrollment recovery cleanup failed");
    }
}

async fn fence_orphaned_containers(store: &WorkerStore) {
    let created_before = Utc::now()
        - chrono::Duration::from_std(ORPHAN_GRACE)
            .expect("worker orphan grace duration fits chrono");
    match store
        .mark_orphaned_container_workloads_absent(created_before, BATCH_SIZE)
        .await
    {
        Ok(orphaned) if !orphaned.is_empty() => {
            tracing::warn!(
                count = orphaned.len(),
                "fenced worker workloads without committed container bookkeeping"
            );
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(%error, "worker orphan cleanup failed"),
    }
}

async fn expire_sessions(store: &WorkerStore, service: &WorkerService) {
    match store.expire_sessions(BATCH_SIZE).await {
        Ok(expired) => {
            for worker_id in expired {
                crate::services::error_inbox::capture::process_failure(
                    "Worker",
                    "WorkerSessionExpired",
                    crate::services::error_inbox::Context {
                        worker_id: Some(worker_id),
                        ..Default::default()
                    },
                );
                service.registry().disconnect(worker_id).await;
            }
        }
        Err(error) => tracing::warn!(%error, "worker session expiry failed"),
    }
}

async fn reconcile_batch(store: &WorkerStore, service: &WorkerService) {
    let retry_before = Utc::now()
        - chrono::Duration::from_std(DISPATCH_RETRY)
            .expect("worker dispatch retry duration fits chrono");
    let due = match store.list_due_workloads(retry_before, BATCH_SIZE).await {
        Ok(due) => due,
        Err(error) => {
            tracing::warn!(%error, "worker workload reconciliation query failed");
            return;
        }
    };
    for due_workload in due {
        let message = match command_for(&due_workload) {
            Ok(message) => message,
            Err(error) => {
                let workload = &due_workload.workload;
                let diagnostic = format!("worker command validation failed: {error}");
                match store
                    .quarantine_workload(
                        workload.id,
                        workload.assignment_id,
                        workload.generation,
                        &diagnostic,
                    )
                    .await
                {
                    Ok(true) => tracing::error!(
                        workload_id = %workload.id,
                        generation = workload.generation,
                        %error,
                        "quarantined worker workload that cannot be reconciled"
                    ),
                    Ok(false) => tracing::debug!(
                        workload_id = %workload.id,
                        generation = workload.generation,
                        "invalid worker workload was concurrently repaired or quarantined"
                    ),
                    Err(quarantine_error) => tracing::warn!(
                        workload_id = %workload.id,
                        generation = workload.generation,
                        %error,
                        %quarantine_error,
                        "failed to quarantine invalid worker workload"
                    ),
                }
                continue;
            }
        };
        let dispatch = dispatch_selected(service.registry(), &due_workload, message).await;
        if should_defer_retry(&dispatch) {
            if let Err(error) = store
                .mark_dispatched(
                    due_workload.session.fence,
                    due_workload.workload.id,
                    due_workload.workload.assignment_id,
                    due_workload.workload.generation,
                )
                .await
            {
                tracing::warn!(
                    workload_id = %due_workload.workload.id,
                    %error,
                    "failed to defer worker command retry"
                );
            }
            continue;
        }
        match dispatch {
            Err(WorkerError::Offline | WorkerError::StaleSession) => {}
            Err(error) => tracing::warn!(
                workload_id = %due_workload.workload.id,
                %error,
                "worker command dispatch failed"
            ),
            Ok(_) => unreachable!("successful dispatches defer retry"),
        }
    }
}

async fn dispatch_selected(
    registry: &WorkerRegistry,
    due: &DueWorkload,
    message: ControlMessage,
) -> WorkerResult<Uuid> {
    let selected = due.session.fence;
    let fence = selected.try_into()?;
    registry
        .send_to_session(selected.worker_id, &fence, message)
        .await
}

fn should_defer_retry(dispatch: &Result<Uuid, WorkerError>) -> bool {
    matches!(
        dispatch,
        Ok(_) | Err(WorkerError::Busy | WorkerError::Offline | WorkerError::StaleSession)
    )
}

fn command_for(due: &DueWorkload) -> Result<ControlMessage, WorkerError> {
    let generation = u64::try_from(due.workload.generation)
        .map_err(|_| WorkerError::Authority("negative workload generation".into()))?;
    let fence = WorkloadFence {
        workload_id: due.workload.id,
        assignment_id: due.workload.assignment_id,
        generation,
    };
    Ok(match due.workload.desired_state {
        WorkloadDesiredState::Present => {
            let spec: ValidatedWorkloadSpec =
                serde_json::from_value(due.workload.definition.spec.clone()).map_err(|error| {
                    WorkerError::Authority(format!("invalid stored workload spec: {error}"))
                })?;
            ControlMessage::EnsureWorkload(EnsureWorkload {
                command_id: Uuid::new_v4(),
                fence,
                spec_hash: hex::encode(due.workload.definition.spec_hash_sha256),
                timeout_ms: COMMAND_TIMEOUT_MS,
                spec,
            })
        }
        WorkloadDesiredState::Absent => ControlMessage::EnsureAbsent(EnsureAbsent {
            command_id: Uuid::new_v4(),
            fence,
            spec_hash: hex::encode(due.workload.definition.spec_hash_sha256),
            timeout_ms: COMMAND_TIMEOUT_MS,
        }),
    })
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use serde_json::json;

    use super::*;
    use crate::services::worker_store::{
        PlatformOs, ResourceReservation, SessionFence, WorkerSession, WorkerWorkload,
        WorkloadDefinition, WorkloadObservedState,
    };

    fn due(desired_state: WorkloadDesiredState) -> DueWorkload {
        let worker_id = Uuid::new_v4();
        let workload_id = Uuid::new_v4();
        let assignment_id = Uuid::new_v4();
        let spec = json!({
            "gameKind": "jeopardy",
            "platform": {"operatingSystem": "linux", "architecture": "amd64"},
            "services": [{
                "name": "challenge",
                "image": {"type": "registryDigest", "repository": "example.invalid/c", "digest": format!("sha256:{}", "a".repeat(64))},
                "resources": {"cpuMillis": 100, "memoryBytes": 1048576},
                "replicas": 1,
                "stateless": false,
                "environment": {},
                "ports": [{"name": "service", "containerPort": 8080, "protocol": "tcp"}]
            }],
            "primaryEndpoint": {"service": "challenge", "port": "service"}
        });
        DueWorkload {
            workload: WorkerWorkload {
                id: workload_id,
                owner_kind: "container".into(),
                owner_key: "test".into(),
                worker_id,
                assignment_id,
                generation: 1,
                definition: WorkloadDefinition {
                    spec,
                    spec_hash_sha256: [7; 32],
                    required_os: PlatformOs::Linux,
                    required_architecture: "amd64".into(),
                    required_runtime: "docker".into(),
                    reservation: ResourceReservation {
                        cpu_millis: 100,
                        memory_bytes: 1_048_576,
                        slots: 1,
                    },
                },
                required_labels: json!({}),
                desired_state,
                observed_state: WorkloadObservedState::Unknown,
                observed_session_epoch: None,
                observed_message: None,
                observed_at: None,
                ready_at: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            },
            session: WorkerSession {
                fence: SessionFence {
                    worker_id,
                    session_id: Uuid::new_v4(),
                    session_epoch: 1,
                },
                lease_expires_at: Utc::now(),
            },
        }
    }

    #[test]
    fn present_and_absent_commands_keep_the_same_fence() {
        let present = due(WorkloadDesiredState::Present);
        let absent = DueWorkload {
            workload: WorkerWorkload {
                desired_state: WorkloadDesiredState::Absent,
                ..present.workload.clone()
            },
            session: present.session,
        };
        let present_command = command_for(&present).unwrap();
        let absent_command = command_for(&absent).unwrap();
        assert_eq!(
            present_command.workload_fence(),
            absent_command.workload_fence()
        );
    }

    #[tokio::test]
    async fn replaced_session_receives_neither_old_create_nor_old_cleanup() {
        let registry = WorkerRegistry::new(Default::default());
        let mut row = due(WorkloadDesiredState::Present);
        let selected = row.session.fence;
        let _first = registry
            .register_control(
                selected.worker_id,
                Uuid::new_v4(),
                selected.try_into().unwrap(),
            )
            .await
            .unwrap();
        let replacement = SessionFence {
            session_id: Uuid::new_v4(),
            session_epoch: 2,
            ..selected
        };
        let mut second = registry
            .register_control(
                selected.worker_id,
                Uuid::new_v4(),
                replacement.try_into().unwrap(),
            )
            .await
            .unwrap();
        for state in [WorkloadDesiredState::Present, WorkloadDesiredState::Absent] {
            row.workload.desired_state = state;
            let result = dispatch_selected(&registry, &row, command_for(&row).unwrap()).await;
            assert!(matches!(result, Err(WorkerError::StaleSession)));
        }
        assert!(second.outbound.try_recv().is_err());
        row.session.fence = replacement;
        let id = dispatch_selected(&registry, &row, command_for(&row).unwrap())
            .await
            .unwrap();
        let sent = second.outbound.try_recv().unwrap();
        assert_eq!(id, sent.message_id);
        assert_eq!(sent.session_epoch, 2);
        assert!(matches!(sent.body, ControlMessage::EnsureAbsent(_)));
    }

    #[test]
    fn busy_dispatch_defers_retry_so_the_due_batch_can_advance() {
        assert!(should_defer_retry(&Err(WorkerError::Busy)));
        assert!(should_defer_retry(&Ok(Uuid::new_v4())));
        assert!(should_defer_retry(&Err(WorkerError::Offline)));
        assert!(should_defer_retry(&Err(WorkerError::StaleSession)));
        assert!(!should_defer_retry(&Err(WorkerError::Authentication)));
    }

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn poison_generations_are_quarantined_without_starving_valid_work() {
        use super::super::postgres::tests::{spec, AuthorityFixture};

        let fixture = AuthorityFixture::create().await;
        let session = fixture.insert_current_session().await;
        let store = WorkerStore::new(fixture.pool.clone());
        let valid_spec = serde_json::to_value(spec()).unwrap();
        let poison_spec = json!({
            "gameKind": "future-protocol-version",
            "services": [{"replicas": 1}],
            "unknownProtocolField": true
        });
        let mut poison_ids = Vec::with_capacity(BATCH_SIZE as usize);

        for position in 0..BATCH_SIZE + 2 {
            let workload_id = Uuid::new_v4();
            let assignment_id = Uuid::new_v4();
            let poison = position < BATCH_SIZE;
            let desired_state = if position == BATCH_SIZE + 1 {
                "Absent"
            } else {
                "Present"
            };
            if poison {
                poison_ids.push((workload_id, assignment_id));
            }
            sqlx::query(
                r#"INSERT INTO "WorkerWorkloads" (
                       id, owner_kind, owner_key, worker_id, assignment_id,
                       generation, spec_hash_sha256, spec, required_replicas,
                       desired_state, updated_at
                   ) VALUES (
                       $1, 'test', $2, $3, $4, 1, $5, $6, $7, $8,
                       clock_timestamp() - INTERVAL '5 minutes' + $9 * INTERVAL '1 millisecond'
                   )"#,
            )
            .bind(workload_id)
            .bind(format!("poison-fairness-{position}"))
            .bind(session.worker_id)
            .bind(assignment_id)
            .bind([position as u8; 32].as_slice())
            .bind(if poison { &poison_spec } else { &valid_spec })
            .bind(if poison { 1 } else { 2 })
            .bind(desired_state)
            .bind(position)
            .execute(&fixture.pool)
            .await
            .unwrap();
        }

        let first = store
            .list_due_workloads(Utc::now(), BATCH_SIZE)
            .await
            .unwrap();
        assert_eq!(first.len(), BATCH_SIZE as usize);
        for due in first {
            let error = command_for(&due).expect_err("poison spec must not reach a worker");
            assert!(store
                .quarantine_workload(
                    due.workload.id,
                    due.workload.assignment_id,
                    due.workload.generation,
                    &format!("worker command validation failed: {error}"),
                )
                .await
                .unwrap());
        }

        let valid = store
            .list_due_workloads(Utc::now(), BATCH_SIZE)
            .await
            .unwrap();
        assert_eq!(valid.len(), 2, "valid create/delete work must advance next");
        assert!(valid.iter().all(|due| command_for(due).is_ok()));

        let (quarantined, still_reserved, bounded_messages): (i64, i64, i64) = sqlx::query_as(
            r#"SELECT
                       COUNT(*) FILTER (
                           WHERE reconcile_quarantine_generation = generation
                       )::BIGINT,
                       COUNT(*) FILTER (
                           WHERE desired_state = 'Present'
                             AND reserved_slots = 1
                       )::BIGINT,
                       COUNT(*) FILTER (
                           WHERE OCTET_LENGTH(reconcile_quarantine_message) BETWEEN 1 AND 1024
                       )::BIGINT
                     FROM "WorkerWorkloads"
                    WHERE id = ANY($1)"#,
        )
        .bind(
            poison_ids
                .iter()
                .map(|identity| identity.0)
                .collect::<Vec<_>>(),
        )
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(quarantined, BATCH_SIZE);
        assert_eq!(still_reserved, BATCH_SIZE);
        assert_eq!(bounded_messages, BATCH_SIZE);

        let (repair_id, repair_assignment) = poison_ids[0];
        assert!(!store
            .quarantine_workload(repair_id, repair_assignment, 1, "exact replay")
            .await
            .unwrap());
        sqlx::query(
            r#"UPDATE "WorkerWorkloads"
                  SET generation = 2,
                      spec = $2,
                      required_replicas = 2,
                      observed_state = 'Unknown',
                      observed_message = NULL,
                      observed_at = NULL,
                      updated_at = clock_timestamp() - INTERVAL '10 minutes'
                WHERE id = $1 AND assignment_id = $3 AND generation = 1"#,
        )
        .bind(repair_id)
        .bind(&valid_spec)
        .bind(repair_assignment)
        .execute(&fixture.pool)
        .await
        .unwrap();

        let after_repair = store
            .list_due_workloads(Utc::now(), BATCH_SIZE)
            .await
            .unwrap();
        let repaired = after_repair
            .iter()
            .find(|due| due.workload.id == repair_id)
            .expect("newer repaired generation must leave quarantine");
        assert_eq!(repaired.workload.generation, 2);
        assert!(command_for(repaired).is_ok());
        let retained_generation: i64 = sqlx::query_scalar(
            r#"SELECT reconcile_quarantine_generation
                 FROM "WorkerWorkloads" WHERE id = $1"#,
        )
        .bind(repair_id)
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
        assert_eq!(
            retained_generation, 1,
            "repair retains prior audit evidence"
        );

        fixture.destroy().await;
    }
}
