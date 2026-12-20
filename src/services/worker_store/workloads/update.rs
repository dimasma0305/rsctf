#![deny(clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use uuid::Uuid;

use super::super::{
    database_error, DefinitionUpdateOutcome, UpdateWorkload, WorkerStore, WorkerStoreError,
};

impl WorkerStore {
    /// Replace a workload definition (including replica reservations) while
    /// retaining its placement. The generation is an internal command fence,
    /// unrelated to A&D or KotH score calculation.
    pub async fn update_workload_definition(
        &self,
        request: &UpdateWorkload,
    ) -> Result<DefinitionUpdateOutcome, WorkerStoreError> {
        let mut transaction = crate::utils::database::begin_sqlx_transaction(&self.pool)
            .await
            .map_err(database_error)?;
        let outcome = Self::update_workload_definition_on(&mut transaction, request).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(outcome)
    }

    /// The caller can publish the associated route in the same transaction.
    pub(crate) async fn update_workload_definition_on(
        transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        request: &UpdateWorkload,
    ) -> Result<DefinitionUpdateOutcome, WorkerStoreError> {
        let required_replicas = request.definition.validate()?;
        if request.expected_generation < 1 {
            return Err(WorkerStoreError::InvalidInput(
                "expected workload generation must be positive".to_owned(),
            ));
        }
        #[allow(clippy::type_complexity)]
        let current = sqlx::query_as::<
            _,
            (
                Uuid,
                Value,
                i64,
                Vec<u8>,
                Value,
                String,
                String,
                String,
                i64,
                i64,
                i32,
                i32,
            ),
        >(
            r#"SELECT worker_id, required_labels, generation,
                      spec_hash_sha256, spec, required_os,
                      required_architecture, required_runtime,
                      reserved_cpu_millis, reserved_memory_bytes,
                      reserved_slots, required_replicas
                 FROM "WorkerWorkloads"
                WHERE id = $1 AND assignment_id = $2
                  AND desired_state = 'Present'
                FOR UPDATE"#,
        )
        .bind(request.id)
        .bind(request.assignment_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?;
        let Some((
            worker_id,
            required_labels,
            current_generation,
            current_hash,
            current_spec,
            current_os,
            current_architecture,
            current_runtime,
            current_cpu,
            current_memory,
            current_slots,
            current_replicas,
        )) = current
        else {
            return Ok(DefinitionUpdateOutcome::Stale);
        };
        let definition_is_current = current_hash == request.definition.spec_hash_sha256
            && current_spec == request.definition.spec
            && current_os == request.definition.required_os.as_str()
            && current_architecture == request.definition.required_architecture.trim()
            && current_runtime == request.definition.required_runtime.trim()
            && current_cpu == request.definition.reservation.cpu_millis
            && current_memory == request.definition.reservation.memory_bytes
            && current_slots == request.definition.reservation.slots
            && current_replicas == required_replicas;
        if definition_is_current {
            return Ok(request.matching_definition_outcome(current_generation));
        }
        if current_generation != request.expected_generation {
            return Ok(DefinitionUpdateOutcome::Stale);
        }
        request.definition.check_team_kind(&current_spec)?;
        let capacity = sqlx::query_as::<_, (bool, bool)>(concat!(
            r#"SELECT
                   node.platform_os = $3
                   AND node.platform_architecture = $4
                   AND node.runtime_kind = $5
                   AND node.labels @> $6
                   AND "#,
            include_str!("ad_session_capabilities.sql"),
            r#"
                   AND CASE
                       WHEN jsonb_typeof(
                           node.capabilities -> 'maxWorkloadReplicas'
                       ) = 'number'
                       THEN (node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC =
                                TRUNC((node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC)
                            AND (node.capabilities ->> 'maxWorkloadReplicas')::NUMERIC
                                BETWEEN $7 AND 512
                       ELSE FALSE
                   END AS compatible,
                   node.capacity_cpu_millis >= reserved.cpu_millis + $8
                   AND node.capacity_memory_bytes >= reserved.memory_bytes + $9
                   AND node.capacity_slots >= reserved.slots + $10 AS has_capacity
                 FROM "WorkerNodes" node
                 CROSS JOIN (SELECT $11::jsonb AS spec, 'Present' AS desired_state) workload
                 CROSS JOIN LATERAL (
                     SELECT COALESCE(SUM(workload.reserved_cpu_millis), 0)::BIGINT
                                AS cpu_millis,
                            COALESCE(SUM(workload.reserved_memory_bytes), 0)::BIGINT
                                AS memory_bytes,
                            COALESCE(SUM(workload.reserved_slots), 0)::BIGINT AS slots
                       FROM "WorkerWorkloads" workload
                      WHERE workload.worker_id = node.id
                        AND workload.id <> $2
                        AND (
                            workload.desired_state = 'Present'
                            OR workload.observed_state <> 'Absent'
                        )
                 ) reserved
                WHERE node.id = $1
                FOR UPDATE OF node"#
        ))
        .bind(worker_id)
        .bind(request.id)
        .bind(request.definition.required_os.as_str())
        .bind(request.definition.required_architecture.trim())
        .bind(request.definition.required_runtime.trim())
        .bind(&required_labels)
        .bind(required_replicas)
        .bind(request.definition.reservation.cpu_millis)
        .bind(request.definition.reservation.memory_bytes)
        .bind(request.definition.reservation.slots)
        .bind(request.definition.patch_placement_fields())
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?;
        let Some((compatible, has_capacity)) = capacity else {
            return Ok(DefinitionUpdateOutcome::Stale);
        };
        if !compatible {
            return Ok(DefinitionUpdateOutcome::WorkerNoLongerCompatible);
        }
        if !has_capacity {
            return Ok(DefinitionUpdateOutcome::InsufficientCapacity);
        }

        let next_generation = current_generation.checked_add(1).ok_or_else(|| {
            WorkerStoreError::InvalidInput("workload generation is exhausted".to_owned())
        })?;
        let updated = sqlx::query_scalar::<_, i64>(
            r#"UPDATE "WorkerWorkloads"
                  SET generation = $4,
                      spec_hash_sha256 = $5,
                      spec = $6,
                      required_os = $7,
                      required_architecture = $8,
                      required_runtime = $9,
                      reserved_cpu_millis = $10,
                      reserved_memory_bytes = $11,
                      reserved_slots = $12,
                      required_replicas = $13,
                      observed_state = 'Unknown',
                      observed_session_epoch = NULL,
                      observed_message = NULL,
                      observed_at = NULL,
                      ready_at = NULL,
                      updated_at = clock_timestamp()
                WHERE id = $1 AND assignment_id = $2 AND generation = $3
                  AND worker_id = $14 AND desired_state = 'Present'
            RETURNING generation"#,
        )
        .bind(request.id)
        .bind(request.assignment_id)
        .bind(current_generation)
        .bind(next_generation)
        .bind(request.definition.spec_hash_sha256.as_slice())
        .bind(&request.definition.spec)
        .bind(request.definition.required_os.as_str())
        .bind(request.definition.required_architecture.trim())
        .bind(request.definition.required_runtime.trim())
        .bind(request.definition.reservation.cpu_millis)
        .bind(request.definition.reservation.memory_bytes)
        .bind(request.definition.reservation.slots)
        .bind(required_replicas)
        .bind(worker_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?;
        Ok(match updated {
            Some(generation) => DefinitionUpdateOutcome::Updated { generation },
            None => DefinitionUpdateOutcome::Stale,
        })
    }
}
