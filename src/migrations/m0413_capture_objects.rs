//! Retain a private blob reference only after a capture writer has closed.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = include_str!("m0413_capture_objects.sql");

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
