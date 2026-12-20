//! Bound operator history lookups to one service's replacement jobs.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
            CREATE INDEX IF NOT EXISTS ix_ad_service_job_timeline
                ON "ControlPlaneJobs"(game_id,scope_key,challenge_id,created_at_utc DESC,id DESC)
                WHERE kind IN ('AdActivate','AdRollback','AdReset');
        "#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
