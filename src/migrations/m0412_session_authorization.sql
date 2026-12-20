-- Each writing transaction leases a single row until commit. A reader
-- compares every slot, never a global sequence high-water mark: writers may
-- commit out of order. A skipped revision or an oversized transaction means
-- revalidate all active grants. No session secrets or addresses are stored.
CREATE TABLE IF NOT EXISTS "SessionAuthorizationGenerations" (
    slot integer PRIMARY KEY CHECK (slot BETWEEN 0 AND 511),
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    writer bigint,
    topics integer[] NOT NULL DEFAULT '{}' CHECK (cardinality(topics) <= 32)
) WITH (fillfactor = 70);
INSERT INTO "SessionAuthorizationGenerations"(slot)
    SELECT generate_series(0,511) ON CONFLICT DO NOTHING;
CREATE UNIQUE INDEX IF NOT EXISTS ux_session_authorization_writer
    ON "SessionAuthorizationGenerations"(writer) WHERE writer IS NOT NULL;

CREATE OR REPLACE FUNCTION rsctf_touch_session_topic(family integer, subject integer)
RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    xid bigint := pg_current_xact_id()::text::bigint;
    topic integer := (family << 16) | (subject & 65535);
    chosen integer;
    seen integer[];
BEGIN
    IF topic IS NULL THEN RETURN; END IF;
    SELECT slot, topics INTO chosen, seen FROM "SessionAuthorizationGenerations"
     WHERE writer=xid;
    IF FOUND THEN
        IF 0 = ANY(seen) OR topic = ANY(seen) THEN RETURN; END IF;
        UPDATE "SessionAuthorizationGenerations"
           SET topics = CASE WHEN topic = 0 OR cardinality(seen) >= 32 THEN ARRAY[0]
                             ELSE array_append(seen, topic) END
         WHERE slot=chosen;
        RETURN;
    END IF;

    -- Skip other writers. Locking one slot per edited account or instance
    -- would impose another lock order on roster and runtime transactions.
    SELECT slot INTO chosen FROM "SessionAuthorizationGenerations"
     WHERE slot >= (xid % 512)::integer ORDER BY slot LIMIT 1 FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        SELECT slot INTO chosen FROM "SessionAuthorizationGenerations"
         ORDER BY slot LIMIT 1 FOR UPDATE SKIP LOCKED;
    END IF;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Session authorization publication is busy' USING ERRCODE='40001';
    END IF;
    UPDATE "SessionAuthorizationGenerations"
       SET revision=revision+1, writer=xid, topics=ARRAY[topic] WHERE slot=chosen;
END $$;

-- Only a 16-bit bucket is used for routing hints. Bucket collisions can
-- request an extra authoritative read but cannot confer access.
CREATE OR REPLACE FUNCTION rsctf_session_uuid_bucket(subject uuid) RETURNS integer
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT (get_byte(uuid_send(subject),0) << 8) | get_byte(uuid_send(subject),1)
$$;

CREATE OR REPLACE FUNCTION rsctf_session_authorization() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    item record;
    use_new boolean := TG_OP='INSERT';
BEGIN
    IF TG_OP='TRUNCATE' THEN
        PERFORM rsctf_touch_session_topic(0,0);
        RETURN NULL;
    END IF;
    -- Reports may repeat an unchanged Ready state, and service reconciliation
    -- may rewrite the same endpoint. Only a real change wakes an attached shell.
    IF TG_OP='UPDATE' THEN
        CASE TG_ARGV[0]
          WHEN 'Workload' THEN
            IF (OLD.id, OLD.assignment_id, OLD.generation, OLD.worker_id, OLD.owner_kind, OLD.owner_key,
                OLD.desired_state, OLD.observed_state, OLD.spec->'primaryEndpoint'->>'service')
               IS NOT DISTINCT FROM
               (NEW.id, NEW.assignment_id, NEW.generation, NEW.worker_id, NEW.owner_kind, NEW.owner_key,
                NEW.desired_state, NEW.observed_state, NEW.spec->'primaryEndpoint'->>'service')
            THEN RETURN NULL; END IF;
          WHEN 'Service' THEN
            IF (OLD.participation_id, OLD.challenge_id, OLD.container_id, OLD.published_image_backend, OLD.host, OLD.port)
               IS NOT DISTINCT FROM
               (NEW.participation_id, NEW.challenge_id, NEW.container_id, NEW.published_image_backend, NEW.host, NEW.port)
            THEN RETURN NULL; END IF;
          ELSE NULL;
        END CASE;
    END IF;
    LOOP
        IF use_new THEN item := NEW; ELSE item := OLD; END IF;
        CASE TG_ARGV[0]
          WHEN 'Account' THEN
            PERFORM rsctf_touch_session_topic(1,rsctf_session_uuid_bucket(item.id));
            -- Team-wide credentials also depend on every member's ban state.
            IF TG_OP='DELETE' OR NEW.role IS DISTINCT FROM OLD.role THEN
                PERFORM rsctf_touch_session_topic(11,0);
            END IF;
          WHEN 'Game' THEN PERFORM rsctf_touch_session_topic(2,item.id);
          WHEN 'GamePolicy' THEN PERFORM rsctf_touch_session_topic(2,item.game_id);
          WHEN 'Team' THEN PERFORM rsctf_touch_session_topic(3,item.id);
          WHEN 'Roster' THEN PERFORM rsctf_touch_session_topic(3,item.team_id);
          WHEN 'Participation' THEN PERFORM rsctf_touch_session_topic(4,item.id);
          WHEN 'Membership' THEN PERFORM rsctf_touch_session_topic(4,item.participation_id);
          WHEN 'Identity' THEN
            IF item.participation_id IS NOT NULL THEN
                PERFORM rsctf_touch_session_topic(1,rsctf_session_uuid_bucket(item.user_id));
            END IF;
          WHEN 'Challenge' THEN PERFORM rsctf_touch_session_topic(5,item.id);
          WHEN 'ChallengePolicy' THEN PERFORM rsctf_touch_session_topic(5,item.challenge_id);
          WHEN 'Container' THEN
            PERFORM rsctf_touch_session_topic(6,rsctf_session_uuid_bucket(item.id));
          WHEN 'Instance' THEN
            PERFORM rsctf_touch_session_topic(6,rsctf_session_uuid_bucket(item.container_id));
          WHEN 'Exercise' THEN PERFORM rsctf_touch_session_topic(7,item.id);
          WHEN 'Key' THEN PERFORM rsctf_touch_session_topic(8,item.id);
          WHEN 'Round' THEN PERFORM rsctf_touch_session_topic(9,item.game_id);
          WHEN 'Peer' THEN PERFORM rsctf_touch_session_topic(10,rsctf_session_uuid_bucket(item.user_id));
          WHEN 'Proof' THEN PERFORM rsctf_touch_session_topic(12,item.participation_id);
          WHEN 'Capture' THEN PERFORM rsctf_touch_session_topic(12,item.attacker_participation_id);
          WHEN 'Evidence' THEN PERFORM rsctf_touch_session_topic(13,0);
          WHEN 'Workload' THEN PERFORM rsctf_touch_session_topic(14,rsctf_session_uuid_bucket(item.id));
          WHEN 'Service' THEN PERFORM rsctf_touch_session_topic(15,item.participation_id);
        END CASE;
        EXIT WHEN use_new OR TG_OP <> 'UPDATE';
        use_new := TRUE;
    END LOOP;
    RETURN NULL;
END $$;

-- Only authorization attributes participate. Activity timestamps, heartbeat,
-- checker status, flag placement and ordinary lease extensions stay off the path.
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, role, security_stamp, email_confirmed
ON "AspNetUsers" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Account');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, start_time_utc, end_time_utc, deletion_pending, vpn_access_required, vpn_policy_revision, private_key, ad_flag_lifetime_ticks
ON "Games" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Game');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, captain_id, invite_token, deletion_pending
ON "Teams" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Team');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF team_id, user_id
ON "TeamMembers" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Roster');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, game_id, team_id, status, division_id
ON "Participations" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Participation');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF user_id, game_id, team_id, participation_id
ON "UserParticipations" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Membership');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF user_id, game_id, team_id, participation_id, observed_at_utc
ON "IdentityObservations" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Identity');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, game_id, default_permissions
ON "Divisions" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('GamePolicy');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF challenge_id, division_id, permissions
ON "DivisionChallengeConfigs" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('ChallengePolicy');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, game_id, "Type", is_enabled, deletion_pending, review_status, shared_container_id, ad_self_hosted, ad_ssh_requires_flag, ad_allow_own_flag_for_ssh_unlock, ad_ssh_own_flag_since
ON "GameChallenges" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Challenge');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF challenge_id, zip_patch_enabled
ON "AdPatchStarters" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('ChallengePolicy');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, is_proxy, container_id, ip, port, game_instance_id, exercise_instance_id
ON "Containers" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Container');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, container_id, participation_id, challenge_id
ON "GameInstances" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Instance');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF id, container_id, user_id, is_loaded, exercise_id
ON "ExerciseInstances" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Instance');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, publish_time_utc, is_enabled
ON "ExerciseChallenges" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Exercise');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF id, participation_id, fingerprint, public_key
ON "AdSshKeys" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Key');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF id, game_id, number, start_time_utc
ON "AdRounds" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Round');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF service_id, participation_id, challenge_id, flag_id, planted_round
ON "AdSshOwnFlagProofs" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Proof');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF attacker_participation_id, victim_team_service_id, flag_id
ON "AdAttacks" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Capture');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, team_service_id, round_id
ON "AdFlags" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Evidence');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, challenge_id, game_id, participation_id
ON "AdTeamServices" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Evidence');
CREATE OR REPLACE TRIGGER rsctf_session_service
AFTER DELETE OR UPDATE OF participation_id, challenge_id, container_id, published_image_backend, host, port
ON "AdTeamServices" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Service');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER DELETE OR UPDATE OF id, assignment_id, generation, worker_id, owner_kind, owner_key, desired_state, observed_state, spec
ON "WorkerWorkloads" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Workload');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF id, game_id, participation_id, user_id, address, generation, revoked_at_utc
ON "EventVpnUserPeers" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('Peer');
CREATE OR REPLACE TRIGGER rsctf_session_authorization
AFTER INSERT OR DELETE OR UPDATE OF game_id, created_at_utc, expires_at_utc, revoked_at_utc
ON "EventVpnGateOverrides" FOR EACH ROW EXECUTE FUNCTION rsctf_session_authorization('GamePolicy');

DO $$
DECLARE
    source text;
BEGIN
    FOR source IN
        SELECT DISTINCT c.relname FROM pg_trigger t
        JOIN pg_class c ON c.oid=t.tgrelid
        JOIN pg_namespace n ON n.oid=c.relnamespace
        WHERE t.tgname='rsctf_session_authorization'
          AND t.tgfoid='rsctf_session_authorization()'::regprocedure
          AND n.nspname=current_schema()
    LOOP
        EXECUTE format('CREATE OR REPLACE TRIGGER rsctf_session_truncate
            AFTER TRUNCATE ON %I FOR EACH STATEMENT EXECUTE FUNCTION rsctf_session_authorization()', source);
    END LOOP;
END $$;
