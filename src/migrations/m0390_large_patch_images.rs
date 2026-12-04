use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "AdPatchCandidates" DROP CONSTRAINT IF EXISTS "AdPatchCandidates_archive_bytes_check";
ALTER TABLE "AdPatchCandidates" ALTER COLUMN archive_bytes TYPE BIGINT;
ALTER TABLE "AdPatchCandidates" ADD CONSTRAINT "AdPatchCandidates_archive_bytes_check"
    CHECK (archive_bytes BETWEEN 1 AND 2147483648);
ALTER TABLE "AdPatchCandidateChunks" DROP CONSTRAINT IF EXISTS "AdPatchCandidateChunks_part_check";
ALTER TABLE "AdPatchCandidateChunks" ADD CONSTRAINT "AdPatchCandidateChunks_part_check"
    CHECK (part BETWEEN 0 AND 2047);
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
