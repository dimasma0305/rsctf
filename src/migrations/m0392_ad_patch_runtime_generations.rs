use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const LINEAGE_SQL: &str = r#"
ALTER TABLE "AdPatchStarters" ADD COLUMN IF NOT EXISTS runtime_generation BIGINT NOT NULL DEFAULT 0
    CHECK (runtime_generation >= 0);
ALTER TABLE "AdPatchBuilds" ADD COLUMN IF NOT EXISTS runtime_generation BIGINT NOT NULL DEFAULT 0
    CHECK (runtime_generation >= 0);

-- Capture the generation at admission, not when a delayed job finally runs.
CREATE OR REPLACE FUNCTION rsctf_pin_patch_job_generation() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE generation BIGINT;
BEGIN
    IF NEW.kind IN ('AdReset','AdRollback','AdActivate') THEN
        SELECT runtime_generation INTO generation FROM "AdPatchStarters"
         WHERE challenge_id=NEW.challenge_id FOR SHARE;
        IF FOUND THEN
            NEW.input := NEW.input || jsonb_build_object('patchRuntimeGeneration',generation);
        END IF;
    END IF;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER pin_patch_job_generation BEFORE INSERT ON "ControlPlaneJobs"
FOR EACH ROW EXECUTE FUNCTION rsctf_pin_patch_job_generation();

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
  AND (s.last_reset_at IS NULL OR s.last_reset_at <= clock_timestamp()
       - make_interval(secs => greatest(30,coalesce(g.ad_reset_cooldown_minutes::bigint*60,300))))
  AND s.host<>'' AND s.port BETWEEN 1 AND 65535
  AND s.published_image_backend=s.container_id
  AND s.published_image_ref NOT IN (COALESCE(c.registry_image_ref,c.local_image_ref),c.config_digest);
"#;

pub(crate) const AUDIT_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS "AdPatchMaintenanceServiceImages" (
    window_id UUID NOT NULL REFERENCES "CompetitionMaintenanceWindows"(id) ON DELETE CASCADE,
    service_id INTEGER NOT NULL REFERENCES "AdTeamServices"(id) ON DELETE CASCADE,
    published_image_ref TEXT,
    previous_image_ref TEXT,
    PRIMARY KEY(window_id,service_id)
);
"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(LINEAGE_SQL).await?;
        db.execute_unprepared(AUDIT_SQL).await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
