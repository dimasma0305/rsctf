//! Hosted SSH proof is separate from scored captures and permanent ZIP unlocks.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const UP_SQL: &str = r#"
ALTER TABLE "GameChallenges"
    ADD COLUMN IF NOT EXISTS ad_allow_own_flag_for_ssh_unlock BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS ad_ssh_own_flag_since TIMESTAMPTZ;
ALTER TABLE "GameChallenges" ALTER COLUMN ad_allow_own_flag_for_ssh_unlock SET DEFAULT FALSE;

-- Before opt-in the state API could display the team's defense flag. Only flags
-- from rounds started after the policy was enabled can count as private proof.
CREATE OR REPLACE FUNCTION rsctf_ssh_own_flag_policy() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.ad_allow_own_flag_for_ssh_unlock = NEW.ad_allow_own_flag_for_ssh_unlock THEN
        NEW.ad_ssh_own_flag_since := OLD.ad_ssh_own_flag_since;
        RETURN NEW;
    END IF;
    IF TG_OP = 'UPDATE' AND current_setting('rsctf.maintenance_writer', TRUE) IS DISTINCT FROM 'on'
       AND EXISTS (SELECT 1 FROM "CompetitionMaintenanceWindows"
                    WHERE game_id = OLD.game_id AND state = 'Applying') THEN
        RAISE EXCEPTION 'Maintenance is applying this competition; retry after completion'
            USING ERRCODE = '40001';
    END IF;
    NEW.ad_ssh_own_flag_since := CASE WHEN NEW.ad_allow_own_flag_for_ssh_unlock THEN clock_timestamp() END;
    RETURN NEW;
END $$;
DROP TRIGGER IF EXISTS tr_ssh_own_flag_policy ON "GameChallenges";
CREATE TRIGGER tr_ssh_own_flag_policy BEFORE INSERT OR UPDATE OF
    ad_allow_own_flag_for_ssh_unlock, ad_ssh_own_flag_since ON "GameChallenges"
    FOR EACH ROW EXECUTE FUNCTION rsctf_ssh_own_flag_policy();

DO $$ BEGIN
    IF NOT EXISTS (SELECT FROM pg_constraint WHERE conrelid = '"GameChallenges"'::regclass
                   AND conname = 'ck_hosted_ssh_own_flag') THEN
        ALTER TABLE "GameChallenges" ADD CONSTRAINT ck_hosted_ssh_own_flag
            CHECK (NOT ad_allow_own_flag_for_ssh_unlock OR
                   ("Type" = 4 AND ad_ssh_requires_flag AND NOT ad_self_hosted AND ad_ssh_own_flag_since IS NOT NULL));
    END IF;
END $$;

-- Include the new field in the existing bulk-editor revision fence. One
-- definition update must still produce only one configuration revision.
DROP TRIGGER IF EXISTS tr_game_challenge_configuration_revision ON "GameChallenges";
CREATE TRIGGER tr_game_challenge_configuration_revision
AFTER INSERT OR DELETE OR UPDATE OF
    game_id, title, content, category, "Type", hints, is_enabled,
    deletion_pending, deadline_utc, submission_limit, container_image,
    memory_limit, storage_limit, cpu_count, expose_port, workload_spec,
    file_name, flag_template, review_status, review_note, attachment_id,
    enable_traffic_capture, enable_shared_container, disable_blood_bonus,
    original_score, min_score_rate, difficulty, score_curve, network_mode,
    variant_mode, variant_generator_build_context_subdir, solve_receipt_mode,
    receipt_verifier_identity, ad_checker_image, ad_allow_egress,
    ad_allow_self_reset, ad_ssh_requires_flag, ad_allow_own_flag_for_ssh_unlock, ad_self_hosted,
    ad_scoring_weight
ON "GameChallenges" FOR EACH ROW
EXECUTE FUNCTION bump_challenge_configuration_revision();

CREATE TABLE IF NOT EXISTS "AdSshOwnFlagProofs" (
    service_id INTEGER PRIMARY KEY REFERENCES "AdTeamServices"(id) ON DELETE CASCADE,
    participation_id INTEGER NOT NULL,
    challenge_id INTEGER NOT NULL,
    flag_id INTEGER NOT NULL REFERENCES "AdFlags"(id) ON DELETE CASCADE,
    planted_round INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_ssh_own_flag_proof_flag ON "AdSshOwnFlagProofs"(flag_id);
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
