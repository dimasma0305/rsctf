-- A decision doubles as a restore point. One row per confirmed operation,
-- never one per tick. A removed challenge cannot leave an active override.
CREATE TABLE IF NOT EXISTS "ChallengeScoreDecisions" (
    id uuid PRIMARY KEY,
    game_id integer NOT NULL REFERENCES "Games"(id) ON DELETE CASCADE,
    challenge_id integer NOT NULL REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    actor_id uuid NOT NULL,
    decided_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    reason text NOT NULL CHECK (octet_length(reason) BETWEEN 1 AND 512),
    action text NOT NULL CHECK (action IN ('Reset','Restore','Live','ChangeType')),
    previous_type smallint NOT NULL,
    next_type smallint NOT NULL,
    source_id uuid,
    preview_digest text NOT NULL,
    snapshot jsonb,
    CHECK ((action = 'ChangeType') = (snapshot IS NULL)),
    CHECK ((action = 'Restore') = (source_id IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS ix_challenge_decisions_history
    ON "ChallengeScoreDecisions" (game_id, challenge_id, decided_at DESC, id DESC);

-- Only current decisions need to be read on a scoreboard cache miss.
CREATE TABLE IF NOT EXISTS "ChallengeScorePolicies" (
    game_id integer NOT NULL REFERENCES "Games"(id) ON DELETE CASCADE,
    challenge_id integer NOT NULL REFERENCES "GameChallenges"(id) ON DELETE CASCADE,
    family smallint NOT NULL CHECK (family IN (0,4,5)),
    decision_id uuid NOT NULL REFERENCES "ChallengeScoreDecisions"(id) ON DELETE CASCADE,
    points jsonb NOT NULL CHECK (jsonb_typeof(points) = 'object'),
    PRIMARY KEY (game_id, family, challenge_id)
);
