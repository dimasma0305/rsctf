use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const ACCESS_SQL: &str = r#"
ALTER TABLE "AdPatchStarters"
    ADD COLUMN IF NOT EXISTS zip_proof_after TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp();

CREATE TABLE IF NOT EXISTS "AdPatchUnlocks" (
    service_id INTEGER PRIMARY KEY REFERENCES "AdTeamServices"(id) ON DELETE CASCADE
);
"#;

pub(crate) const WORKER_SQL: &str = r#"
CREATE OR REPLACE VIEW "AdPatchZipEligibleServices" AS
SELECT e.service_id, e.challenge_id
FROM "AdPatchBuildEligibleServices" e
JOIN "AdPatchUnlocks" unlock USING(service_id)
JOIN "AdPatchStarters" starter USING(challenge_id)
WHERE starter.zip_patch_enabled;

CREATE OR REPLACE VIEW "AdPatchActivationTargets" AS
SELECT c.service_id, c.revision, b.attempt, c.registry_image_ref, s.container_id, ch.runtime_profile
FROM "AdPatchCandidates" c
JOIN "AdPatchBuilds" b USING(service_id,revision)
JOIN "AdPatchZipEligibleServices" e USING(service_id)
JOIN "AdTeamServices" s ON s.id=c.service_id
JOIN "GameChallenges" ch ON ch.id=s.challenge_id
JOIN "Games" g ON g.id=s.game_id
JOIN "AdPatchStarters" starter ON starter.challenge_id=ch.id
WHERE b.status='Ready' AND c.registry_image_ref IS NOT NULL
  AND ch.ad_allow_self_reset AND starter.runtime_image_ref IS NOT NULL
  AND (s.last_reset_at IS NULL OR s.last_reset_at <= clock_timestamp()
       - make_interval(secs => greatest(30,coalesce(g.ad_reset_cooldown_minutes::bigint*60,300))))
  AND s.host<>'' AND s.port BETWEEN 1 AND 65535
  AND s.published_image_backend=s.container_id
  AND s.published_image_ref NOT IN (c.registry_image_ref,c.config_digest);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(ACCESS_SQL).await?;
        db.execute_unprepared(WORKER_SQL).await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
