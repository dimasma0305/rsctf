use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "AdPatchStarters"
    ADD COLUMN IF NOT EXISTS share_deployed_zips BOOLEAN NOT NULL DEFAULT TRUE;

-- Never issue a publication for a deployment made while sharing was off.
-- Re-enabling the challenge does not backfill those deployments.
CREATE OR REPLACE FUNCTION rsctf_publish_team_patch_zip() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO "AdPublishedPatchZips"(job_id,service_id,revision,commit_id,delay_ticks)
    SELECT NEW.job_id,NEW.service_id,r.revision,r.commit_id,p.team_delay_ticks
      FROM "ControlPlaneJobs" j
      JOIN "AdPatchActivityPolicies" p ON p.game_id=j.game_id AND p.enabled
      JOIN "AdPatchStarters" a ON a.challenge_id=j.challenge_id AND a.zip_patch_enabled
      JOIN "AdPatchRevisions" r ON r.service_id=NEW.service_id
       AND r.revision::text=j.input->>'candidateRevision'
     WHERE j.id=NEW.job_id AND j.input @> '{"playerPolicy":true}'::jsonb
       AND p.team_delay_ticks IS NOT NULL AND a.share_deployed_zips
       AND (a.allow_starter_download OR a.starter_download_after_unlock)
    ON CONFLICT(job_id) DO NOTHING;
    RETURN NEW;
END $$;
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
