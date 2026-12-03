use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "AdPatchStarters" ADD COLUMN IF NOT EXISTS build_dockerfile TEXT
    CHECK (build_dockerfile IS NULL OR octet_length(build_dockerfile) BETWEEN 1 AND 65536);
ALTER TABLE "AdPatchBuilds" ADD COLUMN IF NOT EXISTS phase TEXT;
ALTER TABLE "AdPatchBuilds" ADD COLUMN IF NOT EXISTS failure_code TEXT;
ALTER TABLE "AdPatchBuilds" ADD COLUMN IF NOT EXISTS elapsed_ms BIGINT;
ALTER TABLE "AdPatchCandidates" ADD COLUMN IF NOT EXISTS local_image_ref TEXT
    CHECK (local_image_ref IS NULL OR local_image_ref = config_digest);
ALTER TABLE "AdPatchCandidates" ADD COLUMN IF NOT EXISTS local_daemon_id TEXT;
DROP INDEX IF EXISTS ux_ad_patch_build_busy;
CREATE UNIQUE INDEX IF NOT EXISTS ux_ad_patch_build_busy ON "AdPatchBuilds"(service_id)
    WHERE status='Building';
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
WHERE b.status='Ready' AND COALESCE(c.registry_image_ref,c.local_image_ref) IS NOT NULL
  AND ch.ad_allow_self_reset AND starter.runtime_image_ref IS NOT NULL
  AND (s.last_reset_at IS NULL OR s.last_reset_at <= clock_timestamp()
       - make_interval(secs => greatest(30,coalesce(g.ad_reset_cooldown_minutes::bigint*60,300))))
  AND s.host<>'' AND s.port BETWEEN 1 AND 65535
  AND s.published_image_backend=s.container_id
  AND s.published_image_ref NOT IN (COALESCE(c.registry_image_ref,c.local_image_ref),c.config_digest);

CREATE OR REPLACE VIEW "AdProtectedLocalImages" AS
SELECT lower(s.runtime_image_ref) AS image_id,c.id AS challenge_id
  FROM "AdPatchStarters" s JOIN "GameChallenges" c ON c.id=s.challenge_id
  JOIN "Games" g ON g.id=c.game_id
 WHERE lower(s.runtime_image_ref) LIKE 'sha256:%' AND g.end_time_utc>clock_timestamp()
UNION
SELECT lower(btrim(c.build_image_digest)),c.id
  FROM "GameChallenges" c JOIN "Games" g ON g.id=c.game_id
 WHERE c."Type"=4 AND NOT c.ad_self_hosted AND c.build_status=1
   AND lower(btrim(c.build_image_digest)) LIKE 'sha256:%' AND g.end_time_utc>clock_timestamp()
UNION
SELECT lower(s.published_image_ref),s.challenge_id FROM "AdTeamServices" s JOIN "Games" g ON g.id=s.game_id
 WHERE lower(s.published_image_ref) LIKE 'sha256:%' AND g.end_time_utc>clock_timestamp()
UNION
SELECT lower(s.previous_image_ref),s.challenge_id FROM "AdTeamServices" s JOIN "Games" g ON g.id=s.game_id
 WHERE lower(s.previous_image_ref) LIKE 'sha256:%' AND g.end_time_utc>clock_timestamp()
UNION
SELECT lower(j.input->>'preparedImageRef'),j.challenge_id FROM "ControlPlaneJobs" j JOIN "Games" g ON g.id=j.game_id
 WHERE j.kind IN ('AdReset','AdRollback','AdActivate') AND j.status IN (0,1) AND j.challenge_id IS NOT NULL
   AND j.input ? 'preparedImageRef' AND lower(j.input->>'preparedImageRef') LIKE 'sha256:%'
   AND g.end_time_utc>clock_timestamp()
UNION
SELECT c.local_image_ref,s.challenge_id FROM "AdPatchCandidates" c
  JOIN "AdTeamServices" s ON s.id=c.service_id JOIN "Games" g ON g.id=s.game_id
 WHERE c.local_image_ref IS NOT NULL AND g.end_time_utc>clock_timestamp()
UNION
SELECT lower(j.input->>'candidateImageRef'),j.challenge_id
  FROM "ControlPlaneJobs" j JOIN "Games" g ON g.id=j.game_id
 WHERE j.kind='AdActivate' AND j.status IN (0,1) AND j.challenge_id IS NOT NULL
   AND lower(j.input->>'candidateImageRef') LIKE 'sha256:%' AND g.end_time_utc>clock_timestamp();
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
