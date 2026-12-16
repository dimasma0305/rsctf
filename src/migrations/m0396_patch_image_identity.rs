//! An immutable Docker image ID may identify the config or the manifest.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
-- The original unnamed CHECK's generated suffix depends on existing constraints.
DO $$
DECLARE old_name name;
BEGIN
    FOR old_name IN
        SELECT conname FROM pg_constraint
        WHERE conrelid = '"AdPatchCandidates"'::regclass AND contype='c'
          AND pg_get_expr(conbin,conrelid) =
              '((local_image_ref IS NULL) OR (local_image_ref = config_digest))'
    LOOP
        EXECUTE format('ALTER TABLE "AdPatchCandidates" DROP CONSTRAINT %I', old_name);
    END LOOP;
END $$;
ALTER TABLE "AdPatchCandidates" DROP CONSTRAINT IF EXISTS ad_patch_local_identity;
ALTER TABLE "AdPatchCandidates" ADD CONSTRAINT ad_patch_local_identity
    CHECK (local_image_ref IS NULL OR
           (config_digest IS NOT NULL AND manifest_digest IS NOT NULL AND
            local_image_ref IN (config_digest,manifest_digest)));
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
