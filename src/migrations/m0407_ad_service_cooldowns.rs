//! Successful ZIP activation and starter reset have independent per-service clocks.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "AdTeamServices"
    ADD COLUMN IF NOT EXISTS deploy_available_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_replaced_at TIMESTAMPTZ;

-- The old shared timestamp alone cannot distinguish a starter reset from
-- activation. Only completed ZIP deployments carry a remaining wait across
-- the cutover. A migration retry must never restart or extend a live timer.
UPDATE "AdTeamServices" s
   SET deploy_available_at=recent.finished_at + interval '30 seconds'
  FROM (
      SELECT service_id, max(finished_at) AS finished_at
        FROM "AdDeployedPatchImages"
       WHERE finished_at > statement_timestamp() - interval '30 seconds'
       GROUP BY service_id
  ) recent
 WHERE s.id=recent.service_id AND s.deploy_available_at IS NULL;

-- Both admission and the locked preparation read this view. The same job
-- must be able to recheck its candidate while it owns the replacement slot.
CREATE OR REPLACE VIEW "AdPatchActivationTargets" AS
SELECT c.service_id, c.revision, b.attempt,
       COALESCE(c.registry_image_ref,c.local_image_ref) AS registry_image_ref,
       s.container_id, ch.runtime_profile
FROM "AdPatchCandidates" c
JOIN "AdPatchBuilds" b USING(service_id,revision)
JOIN "AdPatchZipEligibleServices" e USING(service_id)
JOIN "AdTeamServices" s ON s.id=c.service_id
JOIN "GameChallenges" ch ON ch.id=s.challenge_id
JOIN "Games" g ON g.id=s.game_id
JOIN "AdPatchStarters" starter ON starter.challenge_id=ch.id
JOIN "AdPatchPermittedRevisions" permitted ON permitted.service_id=b.service_id AND permitted.revision=b.revision
WHERE b.status='Ready' AND b.runtime_generation=starter.runtime_generation
  AND COALESCE(c.registry_image_ref,c.local_image_ref) IS NOT NULL
  AND ch.ad_allow_self_reset AND starter.runtime_image_ref IS NOT NULL
  AND (s.deploy_available_at IS NULL OR s.deploy_available_at <= clock_timestamp())
  AND s.host<>'' AND s.port BETWEEN 1 AND 65535
  AND s.published_image_backend=s.container_id
  AND s.published_image_ref NOT IN (COALESCE(c.registry_image_ref,c.local_image_ref),c.config_digest);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
