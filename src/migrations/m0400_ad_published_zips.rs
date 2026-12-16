use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
-- A publication is an immutable reference to an explicitly shared snapshot.
-- Old receipts, including replayed jobs, never acquire a publication.
CREATE TABLE IF NOT EXISTS "AdPublishedPatchZips" (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL UNIQUE REFERENCES "AdTeamPatchDeployments"(job_id) ON DELETE CASCADE,
    service_id INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    commit_id TEXT NOT NULL,
    delay_ticks INTEGER NOT NULL CHECK (delay_ticks BETWEEN 1 AND 10000),
    FOREIGN KEY (service_id,revision) REFERENCES "AdPatchRevisions"(service_id,revision) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS ix_ad_published_patch_revision ON "AdPublishedPatchZips"(service_id,revision);

CREATE OR REPLACE FUNCTION rsctf_publish_team_patch_zip() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO "AdPublishedPatchZips"(job_id,service_id,revision,commit_id,delay_ticks)
    SELECT NEW.job_id,NEW.service_id,r.revision,r.commit_id,p.team_delay_ticks
      FROM "ControlPlaneJobs" j
      JOIN "AdPatchActivityPolicies" p ON p.game_id=j.game_id AND p.enabled
      JOIN "AdPatchStarters" a ON a.challenge_id=j.challenge_id AND a.zip_patch_enabled
      JOIN "AdPatchRevisions" r ON r.service_id=NEW.service_id
       AND r.revision::text=j.input->>'candidateRevision' AND r.commit_id=j.input->>'publishCommit'
     WHERE j.id=NEW.job_id AND j.input @> '{"playerPolicy":true}'::jsonb
       AND p.team_delay_ticks::text=j.input->>'publishAfterTicks'
       AND (a.allow_starter_download OR a.starter_download_after_unlock)
    ON CONFLICT(job_id) DO NOTHING;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER rsctf_publish_team_patch_zip
AFTER INSERT ON "AdTeamPatchDeployments"
FOR EACH ROW EXECUTE FUNCTION rsctf_publish_team_patch_zip();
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
