use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
-- NULL preserves anonymous counts for all existing policies.
ALTER TABLE "AdPatchActivityPolicies" ADD COLUMN IF NOT EXISTS team_delay_ticks INTEGER
    CHECK (team_delay_ticks BETWEEN 1 AND 10000);

-- Control jobs expire after seven days. Keep only a deployment receipt for
-- opted-in events. Resolve the actual round at read time since a tick can
-- still be opening when the control worker publishes the replacement.
CREATE TABLE IF NOT EXISTS "AdTeamPatchDeployments" (
    job_id UUID PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES "AdTeamServices"(id) ON DELETE CASCADE,
    finished_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_ad_team_patch_deployments
    ON "AdTeamPatchDeployments"(service_id,finished_at);

CREATE OR REPLACE FUNCTION rsctf_record_team_patch_deployment() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO "AdTeamPatchDeployments"(job_id,service_id,finished_at)
    SELECT NEW.id,s.id,NEW.finished_at_utc
      FROM "AdPatchActivityPolicies" policy
      JOIN "AdTeamServices" s ON s.game_id=policy.game_id AND s.challenge_id=NEW.challenge_id
     WHERE policy.game_id=NEW.game_id AND policy.enabled AND policy.team_delay_ticks IS NOT NULL
       AND NEW.created_at_utc >= policy.changed_at
       AND s.id::text=NEW.input->>'serviceId' AND s.participation_id::text=NEW.input->>'participationId'
    ON CONFLICT(job_id) DO NOTHING;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER rsctf_team_patch_deployed
AFTER INSERT OR UPDATE OF status ON "ControlPlaneJobs"
FOR EACH ROW WHEN (NEW.kind='AdActivate' AND NEW.status=2 AND NEW.result @> '{"reset":true}'::jsonb)
EXECUTE FUNCTION rsctf_record_team_patch_deployment();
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
