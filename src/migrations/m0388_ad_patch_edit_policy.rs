use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const POLICY_SQL: &str = r#"
ALTER TABLE "AdPatchStarters" ADD COLUMN IF NOT EXISTS edit_policy JSONB;

-- The protected projection includes content IDs and canonical Git modes.
-- Compare both directions so additions, deletions and both halves of a rename count.
CREATE OR REPLACE FUNCTION rsctf_patch_allowed(policy jsonb, starter_tree text, manifest text)
RETURNS boolean LANGUAGE SQL IMMUTABLE AS $$
    SELECT CASE WHEN policy IS NULL THEN true ELSE
        policy->>'tree' = starter_tree AND policy->'protected' = (
            SELECT coalesce(jsonb_object_agg(f->>0, f - 0), '{}'::jsonb)
            FROM jsonb_array_elements(manifest::jsonb) f
            WHERE NOT starts_with(f->>0, (policy->>'directory') || '/')
               OR (policy->'protected') ? (f->>0)
        )
    END
$$;

CREATE OR REPLACE VIEW "AdPatchPermittedRevisions" AS
SELECT r.service_id, r.revision FROM "AdPatchRevisions" r
JOIN "AdPatchSourceTrees" t USING(service_id,tree_id)
JOIN "AdTeamServices" s ON s.id=r.service_id
JOIN "AdPatchStarters" st ON st.challenge_id=s.challenge_id
WHERE rsctf_patch_allowed(st.edit_policy,st.tree_id,t.manifest);
"#;

pub(crate) const ACTIVATION_SQL: &str = r#"
CREATE OR REPLACE VIEW "AdPatchActivationTargets" AS
SELECT c.service_id, c.revision, b.attempt, c.registry_image_ref, s.container_id, ch.runtime_profile
FROM "AdPatchCandidates" c
JOIN "AdPatchBuilds" b USING(service_id,revision)
JOIN "AdPatchZipEligibleServices" e USING(service_id)
JOIN "AdTeamServices" s ON s.id=c.service_id
JOIN "GameChallenges" ch ON ch.id=s.challenge_id
JOIN "Games" g ON g.id=s.game_id
JOIN "AdPatchStarters" starter ON starter.challenge_id=ch.id
JOIN "AdPatchPermittedRevisions" permitted ON permitted.service_id=b.service_id AND permitted.revision=b.revision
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
        db.execute_unprepared(POLICY_SQL).await?;
        db.execute_unprepared(ACTIVATION_SQL).await?;
        Ok(())
    }
    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
