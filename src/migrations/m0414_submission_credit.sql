-- Never infer the bearer of a shared token from its creator, the roster or an IP.
-- Retain a tombstone on revocation so a stale rotation cannot restore access.
CREATE TABLE IF NOT EXISTS "AdPlayerApiTokens" (
    participation_id INTEGER NOT NULL REFERENCES "Participations"(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES "AspNetUsers"(id) ON DELETE CASCADE,
    revision BIGINT NOT NULL DEFAULT 0,
    token_hash TEXT UNIQUE,
    owner_stamp_digest BYTEA,
    hint TEXT,
    created_at_utc TIMESTAMPTZ,
    last_rotated_at_utc TIMESTAMPTZ,
    last_used_at_utc TIMESTAMPTZ,
    PRIMARY KEY (participation_id, user_id),
    CHECK (token_hash IS NULL OR
        (length(token_hash) = 64 AND owner_stamp_digest IS NOT NULL
         AND octet_length(owner_stamp_digest) = 32 AND hint IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS ix_ad_player_token_owner ON "AdPlayerApiTokens" (user_id);
ALTER TABLE "PlayerCredentialOperations"
    DROP CONSTRAINT IF EXISTS ck_player_credential_operations_kind,
    ADD CONSTRAINT ck_player_credential_operations_kind
    CHECK (credential_kind IN ('AdToken', 'AdPlayerToken', 'AdSsh', 'KothApi'));

-- A revoked credential must stay revoked even if the member rejoins later.
CREATE OR REPLACE FUNCTION rsctf_retire_personal_ad_token()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE "AdPlayerApiTokens" token
       SET token_hash = NULL, hint = NULL, owner_stamp_digest = NULL,
           revision = revision + 1
      FROM "Participations" p
     WHERE p.id = token.participation_id AND p.team_id = OLD.team_id
       AND token.user_id = OLD.user_id AND token.token_hash IS NOT NULL;
    RETURN OLD;
END;
$$;
DROP TRIGGER IF EXISTS tr_retire_personal_ad_token ON "TeamMembers";
CREATE TRIGGER tr_retire_personal_ad_token AFTER DELETE OR UPDATE OF team_id, user_id ON "TeamMembers"
FOR EACH ROW EXECUTE FUNCTION rsctf_retire_personal_ad_token();

-- Every adjudicated item, including rejected and repeated entries. Unknown flags
-- have no authoritative challenge. No flag material or request data is stored.
CREATE TABLE IF NOT EXISTS "AdSubmissionEvidence" (
    game_id INTEGER NOT NULL REFERENCES "Games"(id) ON DELETE CASCADE,
    batch_id UUID NOT NULL,
    item_index SMALLINT NOT NULL CHECK (item_index BETWEEN 0 AND 99),
    participation_id INTEGER NOT NULL,
    team_id INTEGER NOT NULL,
    user_id UUID,
    challenge_id INTEGER,
    submitted_at TIMESTAMPTZ NOT NULL,
    verdict TEXT NOT NULL CHECK (verdict IN ('accepted','duplicate','wrong','expired',
        'self_attack','ssh_proof','not_started','ended','paused','rejected')),
    attack_id INTEGER UNIQUE,
    PRIMARY KEY (batch_id, item_index),
    CHECK ((verdict = 'accepted') = (attack_id IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS ix_ad_submission_evidence_game
    ON "AdSubmissionEvidence" (game_id, submitted_at DESC);

-- Append only on the scoring path. Neither a subsequent opponent nor another
-- replica, round, or scoring mode can consume a second first place.
CREATE TABLE IF NOT EXISTS "ChallengeFirstBloods" (
    game_id INTEGER NOT NULL REFERENCES "Games"(id) ON DELETE CASCADE,
    challenge_id INTEGER NOT NULL REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    participation_id INTEGER NOT NULL,
    team_id INTEGER NOT NULL,
    user_id UUID,
    submitted_at TIMESTAMPTZ NOT NULL,
    attack_id INTEGER,
    submission_id INTEGER,
    PRIMARY KEY (game_id, challenge_id),
    CHECK (num_nonnulls(attack_id, submission_id) = 1)
);

-- Upgrade under a writer fence. Keep the original evidence untouched and
-- retain historical captures as team-only. FirstSolves excludes partial solves.
LOCK TABLE "AdAttacks", "FirstSolves" IN SHARE ROW EXCLUSIVE MODE;
WITH results AS (
    SELECT s.game_id, s.challenge_id, p.id AS participation_id, p.team_id,
           NULL::uuid AS user_id, a.submitted_at, a.id AS attack_id, NULL::integer AS submission_id
      FROM "AdAttacks" a
      JOIN "AdTeamServices" s ON s.id = a.victim_team_service_id
      JOIN "Participations" p ON p.id = a.attacker_participation_id AND p.game_id = s.game_id
      JOIN "AdRounds" r ON r.id = a.round_id AND r.game_id = s.game_id
     WHERE p.id <> s.participation_id
    UNION ALL
    SELECT s.game_id, s.challenge_id, s.participation_id, s.team_id, s.user_id,
           s.submit_time_utc, NULL::integer, s.id
      FROM "FirstSolves" f
      JOIN "Submissions" s ON s.id = f.submission_id AND s.challenge_id = f.challenge_id
                            AND s.participation_id = f.participation_id
     WHERE s.status = 1
)
INSERT INTO "ChallengeFirstBloods"
    (game_id, challenge_id, participation_id, team_id, user_id, submitted_at, attack_id, submission_id)
SELECT DISTINCT ON (r.game_id, r.challenge_id) r.*
  FROM results r
  JOIN "Games" g ON g.id = r.game_id
  JOIN "GameChallenges" c ON c.game_id = g.id AND c.id = r.challenge_id
  JOIN "Participations" p ON p.id = r.participation_id AND p.game_id = g.id
                         AND p.team_id = r.team_id AND p.status = 1
  LEFT JOIN "Divisions" d ON d.id = p.division_id AND d.game_id = g.id
  LEFT JOIN "DivisionChallengeConfigs" cfg ON cfg.division_id = d.id AND cfg.challenge_id = c.id
 WHERE r.submitted_at >= g.start_time_utc AND r.submitted_at < g.end_time_utc
   AND (c.deadline_utc IS NULL OR r.submitted_at <= c.deadline_utc)
   AND ((c."Type" = 4 AND r.attack_id IS NOT NULL) OR
        (c."Type" BETWEEN 0 AND 3 AND r.submission_id IS NOT NULL))
   AND (p.division_id IS NULL OR (d.id IS NOT NULL AND
        (COALESCE(cfg.permissions, d.default_permissions, 0) & 3072) = 3072))
 ORDER BY r.game_id, r.challenge_id, r.submitted_at, r.participation_id, r.attack_id, r.submission_id
ON CONFLICT (game_id, challenge_id) DO NOTHING;
