//! One expiring external-teardown claim per team. No credentials or personal data.
use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = r#"
    CREATE TABLE IF NOT EXISTS "TeamRemovalLeases" (
        team_id INTEGER PRIMARY KEY REFERENCES "Teams"(id) ON DELETE CASCADE,
        owner_id UUID NOT NULL,
        expires_at_utc TIMESTAMPTZ NOT NULL
    );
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
