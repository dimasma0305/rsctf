//! Reuse one recent shared runtime observation. Never turn a copied receipt
//! into a fresh observation or admit new runtime work without capacity checks.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

pub(super) struct SharedOpen<'a> {
    pub operation_id: Uuid,
    pub actor: Uuid,
    pub scope: &'a str,
    pub game: i32,
    pub challenge: i32,
    pub publication: Option<Uuid>,
    pub definition: Option<&'a str>,
}

impl SharedOpen<'_> {
    /// Caller holds the shared lifecycle fence and has checked the durable
    /// reaper marker. A cold miss continues through exclusive owner admission.
    pub(super) async fn recover<T: DeserializeOwned>(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> AppResult<Option<T>> {
        let Some(definition) = self.definition else {
            return Ok(None);
        };
        let recent: Option<(Uuid, serde_json::Value)> = sqlx::query_as(
            r#"SELECT c.id,op.result
                 FROM "PlayerContainerOperations" op
                 JOIN "GameChallenges" ch ON ch.id=op.challenge_id AND ch.game_id=op.game_id
                 JOIN "Containers" c ON c.id=ch.shared_container_id
                  AND c.id::text=op.result->>'id'
                WHERE op.scope_key=$1 AND op.game_id=$2 AND op.challenge_id=$3
                  AND op.participation_id IS NULL AND op.intent='Create'
                  AND op.state='Succeeded' AND op.definition_fence=$4
                  AND op.shared_verified_at_utc IS NOT NULL
                  AND op.shared_verified_at_utc >= statement_timestamp() - interval '5 seconds'
                  AND c.status=$5 AND c.expect_stop_at > statement_timestamp()
                  AND NOT EXISTS (SELECT 1 FROM "PlayerContainerOperations" active
                                   WHERE active.scope_key=$1 AND active.state='Running')
                ORDER BY op.shared_verified_at_utc DESC,op.operation_id
                LIMIT 1"#,
        )
        .bind(self.scope)
        .bind(self.game)
        .bind(self.challenge)
        .bind(definition)
        .bind(ContainerStatus::Running as i16)
        .fetch_optional(&mut **tx)
        .await
        .map_err(database_error)?;
        let Some((publication, observed)) = recent else {
            return Ok(None);
        };
        if self.publication.is_some_and(|id| id != publication) {
            return Err(AppError::conflict(
                "Shared container ownership changed; refresh and retry",
            ));
        }

        // The operation PK arbitrates identical submissions across replicas.
        // Only the real owner writes shared_verified_at_utc in complete().
        let created = sqlx::query(
            r#"INSERT INTO "PlayerContainerOperations"
                   (operation_id,scope_key,actor_user_id,game_id,participation_id,challenge_id,
                    intent,publication_id,state,result,lease_expires_at_utc,definition_fence)
               VALUES ($1,$2,$3,$4,NULL,$5,'Create',$6,'Succeeded',$7,
                       clock_timestamp()+interval '24 hours',$8)
               ON CONFLICT (operation_id) DO NOTHING"#,
        )
        .bind(self.operation_id)
        .bind(self.scope)
        .bind(self.actor)
        .bind(self.game)
        .bind(self.challenge)
        .bind(publication)
        .bind(&observed)
        .bind(definition)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
        let result = if created.rows_affected() == 1 {
            observed
        } else {
            // A concurrent insert is visible on this new statement. A different
            // binding, owner, active operation or stale publication must go
            // through the normal identity and recovery checks.
            let prior: Option<serde_json::Value> = sqlx::query_scalar(
                r#"SELECT result FROM "PlayerContainerOperations"
                    WHERE operation_id=$1 AND scope_key=$2 AND actor_user_id=$3
                      AND game_id=$4 AND participation_id IS NULL AND challenge_id=$5
                      AND intent='Create' AND state='Succeeded' AND definition_fence=$6
                      AND result->>'id'=$7"#,
            )
            .bind(self.operation_id)
            .bind(self.scope)
            .bind(self.actor)
            .bind(self.game)
            .bind(self.challenge)
            .bind(definition)
            .bind(publication.to_string())
            .fetch_optional(&mut **tx)
            .await
            .map_err(database_error)?;
            let Some(result) = prior else { return Ok(None) };
            result
        };
        serde_json::from_value(result)
            .map(Some)
            .map_err(|error| AppError::internal(error.to_string()))
    }
}
