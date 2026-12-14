use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
-- This is an exclusive cutover. PostgreSQL cannot prove the absence of an
-- anonymous Docker mount or admission-injected PVC on a live endpoint.
DO $cutover$
BEGIN
    LOCK TABLE "AdPatchStarters", "AdTeamServices", "WorkerWorkloads", "ControlPlaneJobs" IN ACCESS EXCLUSIVE MODE;
    IF to_regclass('"AdTeamStorageClaims"') IS NOT NULL THEN
        LOCK TABLE "AdTeamStorageClaims" IN ACCESS EXCLUSIVE MODE;
        IF EXISTS (SELECT FROM "AdTeamStorageClaims") THEN
            RAISE EXCEPTION 'A&D storage claims exist. Preserve team data and retire claims manually before upgrading.';
        END IF;
    END IF;
    IF NOT EXISTS (SELECT FROM pg_attribute WHERE attrelid='"AdPatchStarters"'::regclass
                   AND attname='data_mount_claimed' AND NOT attisdropped) THEN
        RETURN;
    END IF;
    IF EXISTS (SELECT FROM "AdPatchStarters" WHERE data_mount_claimed)
       OR EXISTS (SELECT FROM "WorkerWorkloads" WHERE spec ? 'teamDataMount')
       OR EXISTS (SELECT FROM "ControlPlaneJobs" WHERE input @> '{"preserveDataVolumes":true}' AND finished_at_utc IS NULL)
       OR EXISTS (SELECT FROM "AdTeamServices" s JOIN "GameChallenges" c ON c.id=s.challenge_id
           WHERE NOT c.ad_self_hosted AND (s.container_id IS NOT NULL OR s.host<>'')) THEN
        RAISE EXCEPTION 'A&D storage is claimed or unverified. Inventory and preserve team data, then drain hosted services and pending replacements before upgrading.';
    END IF;
    DROP TABLE IF EXISTS "AdTeamStorageClaims";
    ALTER TABLE "AdPatchStarters" DROP COLUMN IF EXISTS data_mount_claimed, DROP COLUMN IF EXISTS data_mount;
END $cutover$;

-- An old replica reconnecting after cutover cannot publish a starter,
-- candidate or endpoint without passing through a stateless-aware binary.
CREATE OR REPLACE FUNCTION rsctf_stateless_writer() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('rsctf.stateless_ad',true) IS DISTINCT FROM 'on' THEN
        RAISE EXCEPTION 'Hosted A&D requires a coordinated stateless server and worker upgrade';
    END IF;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER stateless_starter BEFORE INSERT OR UPDATE ON "AdPatchStarters"
FOR EACH ROW EXECUTE FUNCTION rsctf_stateless_writer();
CREATE OR REPLACE TRIGGER stateless_candidate BEFORE INSERT OR UPDATE ON "AdPatchCandidates"
FOR EACH ROW EXECUTE FUNCTION rsctf_stateless_writer();
CREATE OR REPLACE TRIGGER stateless_service BEFORE INSERT OR UPDATE OF container_id, published_image_ref ON "AdTeamServices"
FOR EACH ROW WHEN (NEW.container_id IS NOT NULL) EXECUTE FUNCTION rsctf_stateless_writer();
CREATE OR REPLACE TRIGGER stateless_worker BEFORE INSERT OR UPDATE OF spec, desired_state ON "WorkerWorkloads"
FOR EACH ROW WHEN (NEW.spec->>'gameKind'='attackDefense') EXECUTE FUNCTION rsctf_stateless_writer();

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
