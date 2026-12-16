//! Keep different accounts behind a shared address in separate minute buckets.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "HoneypotHits"
    ADD COLUMN IF NOT EXISTS ip_hint TEXT,
    ADD COLUMN IF NOT EXISTS attribution TEXT NOT NULL DEFAULT 'legacy',
    ADD COLUMN IF NOT EXISTS session_owner UUID;
CREATE UNIQUE INDEX IF NOT EXISTS ux_honeypot_attributed_bucket
    ON "HoneypotHits" (bucket_start_utc, bait, source_hash, attribution,
        (COALESCE(user_id, session_owner, '00000000-0000-0000-0000-000000000000'::uuid)))
    WHERE bucket_start_utc IS NOT NULL AND source_hash IS NOT NULL;
DROP INDEX IF EXISTS ux_honeypot_hits_aggregate_bucket;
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
