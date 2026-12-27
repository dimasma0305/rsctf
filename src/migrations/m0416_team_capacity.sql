-- AFTER INSERT checks actual additions, including archive restores. Replays
-- using ON CONFLICT DO NOTHING and existing rosters need no special exemption.
-- A captain transfer is restricted to an existing teammate by the application.
CREATE OR REPLACE FUNCTION rsctf_check_team_capacity() RETURNS trigger
LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    max_teams CONSTANT integer := 10;
    max_members CONSTANT integer := 100;
    participant uuid;
    captain uuid;
    pending boolean;
BEGIN
    IF TG_TABLE_NAME = 'Teams' THEN
        IF NEW.deletion_pending THEN RETURN NULL; END IF;
        participant := NEW.captain_id;
    ELSE
        -- Use separate two-integer lock namespaces for teams and accounts.
        -- Counts run in fresh statements after any concurrent writer commits.
        PERFORM pg_advisory_xact_lock(41601, NEW.team_id);
        SELECT captain_id, deletion_pending INTO STRICT captain, pending
          FROM "Teams" WHERE id = NEW.team_id;
        -- A captain already occupies a slot even without a TeamMembers row.
        IF NEW.user_id = captain THEN RETURN NULL; END IF;
        IF EXISTS (
            SELECT 1 FROM "TeamMembers"
             WHERE team_id = NEW.team_id AND user_id <> captain
             OFFSET (max_members - 1)
        ) THEN
            RAISE EXCEPTION 'Team is full'
                USING ERRCODE = '23514', CONSTRAINT = 'rsctf_team_member_limit';
        END IF;
        IF pending THEN RETURN NULL; END IF;
        participant := NEW.user_id;
    END IF;

    -- A hash collision only serializes two independent users. The query
    -- always uses the complete UUID and counts each team exactly once.
    PERFORM pg_advisory_xact_lock(41602, hashtext(participant::text));
    IF EXISTS (
        SELECT id FROM "Teams" WHERE captain_id = participant AND NOT deletion_pending
        UNION
        SELECT member.team_id FROM "TeamMembers" member
          JOIN "Teams" team ON team.id = member.team_id
         WHERE member.user_id = participant AND NOT team.deletion_pending
        OFFSET max_teams
    ) THEN
        RAISE EXCEPTION 'An account can belong to at most % teams', max_teams
            USING ERRCODE = '23514', CONSTRAINT = 'rsctf_user_team_limit';
    END IF;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS tr_team_capacity ON "Teams";
CREATE TRIGGER tr_team_capacity AFTER INSERT ON "Teams"
    FOR EACH ROW EXECUTE FUNCTION rsctf_check_team_capacity();
DROP TRIGGER IF EXISTS tr_member_capacity ON "TeamMembers";
CREATE TRIGGER tr_member_capacity AFTER INSERT ON "TeamMembers"
    FOR EACH ROW EXECUTE FUNCTION rsctf_check_team_capacity();
