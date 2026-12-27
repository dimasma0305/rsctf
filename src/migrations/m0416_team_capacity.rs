//! Enforce new memberships across player, provisioning and archive writers.
use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = include_str!("m0416_team_capacity.sql");

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"DROP TRIGGER IF EXISTS tr_team_capacity ON "Teams";
               DROP TRIGGER IF EXISTS tr_member_capacity ON "TeamMembers";
               DROP FUNCTION IF EXISTS rsctf_check_team_capacity();"#,
            )
            .await?;
        Ok(())
    }
}
