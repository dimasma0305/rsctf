//! Separate scanner-owned maintenance from administrator-controlled pauses.
//! The retirement record commits with the routing swap and survives a restart.
use sea_orm_migration::prelude::*;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "CompetitionMaintenanceWindows"
    ADD COLUMN IF NOT EXISTS repository_binding_id INTEGER;
CREATE TABLE IF NOT EXISTS "RepositoryRuntimeTargets" (
    challenge_id INTEGER PRIMARY KEY REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    binding_id INTEGER NOT NULL REFERENCES "RepoBindings"(id) ON DELETE CASCADE,
    digest TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_repository_runtime_targets_binding
    ON "RepositoryRuntimeTargets"(binding_id,challenge_id);
CREATE TABLE IF NOT EXISTS "RepositoryRuntimeRetirements" (
    backend_id TEXT PRIMARY KEY,
    container_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX IF NOT EXISTS ix_repository_runtime_retirements_due
    ON "RepositoryRuntimeRetirements" (created_at, backend_id);
"#;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP_SQL).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(r#"
            DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM "RepositoryRuntimeTargets") OR EXISTS (SELECT 1 FROM "RepositoryRuntimeRetirements")
                   OR EXISTS (SELECT 1 FROM "CompetitionMaintenanceWindows"
                         WHERE repository_binding_id IS NOT NULL
                           AND state IN ('Requested', 'Editing', 'Applying'))
                THEN RAISE EXCEPTION 'Finish live repository rollouts before downgrade';
                END IF;
            END $$;
            DROP TABLE "RepositoryRuntimeRetirements", "RepositoryRuntimeTargets";
            ALTER TABLE "CompetitionMaintenanceWindows" DROP COLUMN repository_binding_id;
        "#).await?;
        Ok(())
    }
}
