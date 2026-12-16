use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

// Candidates are disposable and control jobs expire. Keep image provenance
// private to the service, independent of the organizer's ZIP sharing policy.
pub(crate) const UP_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS "AdDeployedPatchImages" (
    service_id INTEGER NOT NULL,
    image_ref TEXT NOT NULL,
    revision INTEGER NOT NULL,
    finished_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (service_id,image_ref),
    FOREIGN KEY (service_id,revision) REFERENCES "AdPatchRevisions"(service_id,revision) ON DELETE CASCADE
);

CREATE OR REPLACE FUNCTION rsctf_record_patch_image(job "ControlPlaneJobs") RETURNS void
LANGUAGE sql AS $$
    INSERT INTO "AdDeployedPatchImages"(service_id,image_ref,revision,finished_at)
    SELECT s.id,job.input->>'candidateImageRef',r.revision,job.finished_at_utc
      FROM "AdTeamServices" s JOIN "AdPatchRevisions" r ON r.service_id=s.id
     WHERE s.game_id=job.game_id AND s.challenge_id=job.challenge_id
       AND s.id::text=job.input->>'serviceId' AND s.participation_id::text=job.input->>'participationId'
       AND r.revision::text=job.input->>'candidateRevision'
       AND job.input->>'candidateImageRef' <> '' AND job.finished_at_utc IS NOT NULL
    ON CONFLICT (service_id,image_ref) DO UPDATE
       SET revision=excluded.revision,finished_at=excluded.finished_at
     WHERE "AdDeployedPatchImages".finished_at < excluded.finished_at
$$;

CREATE OR REPLACE FUNCTION rsctf_deployed_patch_image() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM rsctf_record_patch_image(NEW);
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER rsctf_patch_image_deployed
AFTER INSERT OR UPDATE OF status ON "ControlPlaneJobs"
FOR EACH ROW WHEN (NEW.kind='AdActivate' AND NEW.status=2 AND NEW.result @> '{"reset":true}'::jsonb)
EXECUTE FUNCTION rsctf_deployed_patch_image();

DO $$ BEGIN
    PERFORM rsctf_record_patch_image(j) FROM "ControlPlaneJobs" j
     WHERE j.kind='AdActivate' AND j.status=2 AND j.result @> '{"reset":true}'::jsonb;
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
