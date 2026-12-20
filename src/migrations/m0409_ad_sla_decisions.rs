//! Reversible, per-check SLA decisions. The original verdict remains authoritative for flags.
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
            CREATE TABLE IF NOT EXISTS "AdSlaDecisions" (
                round_id INTEGER NOT NULL,
                team_service_id INTEGER NOT NULL,
                revision BIGINT NOT NULL CHECK (revision > 0),
                excluded BOOLEAN NOT NULL,
                reason TEXT NOT NULL CHECK (
                    (excluded AND reason IN ('PlatformOutage','CheckerFault','DeliveryFault'))
                    OR (NOT excluded AND reason = 'ReviewReversed')
                ),
                actor_id UUID NOT NULL,
                decided_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
                original_status SMALLINT NOT NULL,
                checked_at TIMESTAMPTZ NOT NULL,
                sla_credit DOUBLE PRECISION NOT NULL,
                flag_verified BOOLEAN NOT NULL,
                delivered BOOLEAN,
                attempts INTEGER,
                PRIMARY KEY (round_id,team_service_id,revision),
                FOREIGN KEY (round_id,team_service_id)
                    REFERENCES "AdCheckResults"(round_id,team_service_id) ON DELETE CASCADE
            );
            ALTER TABLE "Games" ADD COLUMN IF NOT EXISTS ad_sla_revision BIGINT NOT NULL DEFAULT 0;
        "#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
