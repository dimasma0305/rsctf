//! A missing local image is a recoverable cache miss, independent of publication.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS "ChallengeImageRepairs" (
    challenge_id INTEGER PRIMARY KEY REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    source_digest TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    last_error TEXT CHECK (octet_length(last_error) <= 256),
    -- NULL marks intentional idle eviction. Only player demand should restore it.
    next_retry_at TIMESTAMPTZ DEFAULT clock_timestamp(),
    claimed_until TIMESTAMPTZ,
    CHECK (attempts = 0 OR (last_error IS NOT NULL AND next_retry_at IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS ix_challenge_image_repairs_due
    ON "ChallengeImageRepairs"(next_retry_at, challenge_id) WHERE next_retry_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_challenge_image_repair_scan
    ON "GameChallenges"(id) WHERE build_status = 1 AND build_context_subdir IS NOT NULL
    AND build_image_digest LIKE 'sha256:%' AND NOT deletion_pending;

-- Edits and imports can invalidate a definition outside the build service.
-- Drop its cooldown and queued work in the same transaction as the edit.
CREATE OR REPLACE FUNCTION rsctf_invalidate_image_repair() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM "ChallengeImageRepairs" WHERE challenge_id = NEW.id;
    RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER invalidate_image_repair
AFTER UPDATE OF build_status, build_image_digest, container_image,
    original_archive_blob_path, build_context_subdir, runtime_profile,
    workload_spec, "Type", ad_self_hosted, deletion_pending ON "GameChallenges"
FOR EACH ROW WHEN (OLD.build_status IS DISTINCT FROM NEW.build_status
    OR OLD.build_image_digest IS DISTINCT FROM NEW.build_image_digest
    OR OLD.container_image IS DISTINCT FROM NEW.container_image
    OR OLD.original_archive_blob_path IS DISTINCT FROM NEW.original_archive_blob_path
    OR OLD.build_context_subdir IS DISTINCT FROM NEW.build_context_subdir
    OR OLD.runtime_profile IS DISTINCT FROM NEW.runtime_profile
    OR OLD.workload_spec IS DISTINCT FROM NEW.workload_spec
    OR OLD.ad_self_hosted IS DISTINCT FROM NEW.ad_self_hosted
    OR OLD."Type" IS DISTINCT FROM NEW."Type" OR NEW.deletion_pending)
EXECUTE FUNCTION rsctf_invalidate_image_repair();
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
