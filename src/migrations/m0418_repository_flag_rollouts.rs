//! A static flag can rotate without changing an immutable image digest.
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
            CREATE TABLE IF NOT EXISTS "RepositoryFlagRollouts" (
                container_id UUID PRIMARY KEY REFERENCES "Containers"(id) ON DELETE CASCADE,
                backend_id TEXT NOT NULL,
                binding_id INTEGER NOT NULL REFERENCES "RepoBindings"(id) ON DELETE CASCADE,
                challenge_id INTEGER NOT NULL REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
                previous_flag_id INTEGER
            );
            CREATE INDEX IF NOT EXISTS ix_repository_flag_rollouts_binding
                ON "RepositoryFlagRollouts"(binding_id, challenge_id);
        "#,
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r#"
            DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM "RepositoryFlagRollouts")
                THEN RAISE EXCEPTION 'Finish pending flag rotations before downgrade';
                END IF;
            END $$;
            DROP TABLE "RepositoryFlagRollouts";
        "#,
            )
            .await?;
        Ok(())
    }
}
