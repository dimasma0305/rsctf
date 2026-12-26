//! Retain attribution separately from scoring evidence and shared team credentials.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = include_str!("m0414_submission_credit.sql");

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
