#![deny(clippy::unwrap_used, clippy::expect_used)]
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "GameChallenges" ADD COLUMN IF NOT EXISTS flag_solve_mode SMALLINT NOT NULL DEFAULT 0;
ALTER TABLE "GameChallenges" ALTER COLUMN flag_solve_mode SET DEFAULT 0;
DO $$ BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'game_challenge_flag_solve_mode' AND conrelid='"GameChallenges"'::regclass) THEN
        ALTER TABLE "GameChallenges" ADD CONSTRAINT game_challenge_flag_solve_mode
            CHECK (flag_solve_mode IN (0, 1) AND (flag_solve_mode = 0 OR ("Type" IN (0, 1) AND variant_mode = 0)));
    END IF;
END $$;
CREATE TABLE IF NOT EXISTS "StaticFlagProgress" (
    participation_id INTEGER NOT NULL REFERENCES "Participations"(id) ON DELETE CASCADE,
    challenge_id INTEGER NOT NULL REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    flag_key BYTEA NOT NULL CHECK (octet_length(flag_key) = 32),
    submission_id INTEGER NOT NULL REFERENCES "Submissions"(id) ON DELETE CASCADE,
    required_count INTEGER NOT NULL CHECK (required_count > 0),
    PRIMARY KEY (participation_id, challenge_id, flag_key),
    UNIQUE (submission_id)
);
CREATE INDEX IF NOT EXISTS static_flag_progress_challenge ON "StaticFlagProgress" (challenge_id, participation_id);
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
