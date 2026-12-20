//! Only an operation owner can supply a fresh runtime observation.
use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = r#"
    ALTER TABLE "PlayerContainerOperations"
      ADD COLUMN IF NOT EXISTS shared_verified_at_utc TIMESTAMPTZ;
    CREATE INDEX IF NOT EXISTS ix_shared_container_observation
      ON "PlayerContainerOperations"(scope_key,shared_verified_at_utc DESC,operation_id)
      WHERE shared_verified_at_utc IS NOT NULL
        AND state='Succeeded' AND intent='Create' AND participation_id IS NULL;
"#;

#[derive(DeriveMigrationName)]
pub struct Migration;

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
