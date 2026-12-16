use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) const UP_SQL: &str = r#"
ALTER TABLE "AdPatchActivityPolicies"
    ADD COLUMN IF NOT EXISTS live_only BOOLEAN NOT NULL DEFAULT false;

-- Install the default on starter registration, including imports and clones.
-- A saved choice (even Private) always takes precedence.
CREATE OR REPLACE FUNCTION rsctf_default_zip_activity() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO "AdPatchActivityPolicies"(game_id,enabled,revision,team_delay_ticks)
    SELECT g.id,true,1,10 FROM "GameChallenges" c JOIN "Games" g ON g.id=c.game_id
    WHERE c.id=NEW.challenge_id AND c."Type"=4 AND NOT c.ad_self_hosted
      AND NOT c.deletion_pending AND NOT g.deletion_pending AND g.start_time_utc>clock_timestamp()
      AND NOT EXISTS(SELECT 1 FROM "AdRounds" r WHERE r.game_id=g.id)
    ON CONFLICT(game_id) DO NOTHING;
    RETURN NEW;
END $$;
CREATE OR REPLACE TRIGGER rsctf_default_zip_activity
AFTER INSERT OR UPDATE OF zip_patch_enabled ON "AdPatchStarters"
FOR EACH ROW WHEN (NEW.zip_patch_enabled)
EXECUTE FUNCTION rsctf_default_zip_activity();

-- Never retroactively enable an ongoing or completed game.
INSERT INTO "AdPatchActivityPolicies"(game_id,enabled,revision,team_delay_ticks)
SELECT DISTINCT g.id,true,1,10
FROM "AdPatchStarters" s JOIN "GameChallenges" c ON c.id=s.challenge_id
JOIN "Games" g ON g.id=c.game_id
WHERE s.zip_patch_enabled AND c."Type"=4 AND NOT c.ad_self_hosted
  AND NOT c.deletion_pending AND NOT g.deletion_pending AND g.start_time_utc>clock_timestamp()
  AND NOT EXISTS(SELECT 1 FROM "AdRounds" r WHERE r.game_id=g.id)
ON CONFLICT(game_id) DO NOTHING;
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
