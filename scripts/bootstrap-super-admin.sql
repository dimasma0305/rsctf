\set ON_ERROR_STOP on
-- Run once using psql -X -v admin_id=<confirmed-admin-uuid>.
BEGIN;
SET LOCAL lock_timeout = '5s';
-- Same RSCTFREG transaction lock as registration and admin_accounts.
SELECT pg_advisory_xact_lock(5932159163413185863);
SELECT set_config('rsctf.bootstrap_admin_id', :'admin_id', true);

DO $bootstrap$
DECLARE
    target uuid := current_setting('rsctf.bootstrap_admin_id')::uuid;
BEGIN
    IF EXISTS (SELECT 1 FROM "AspNetUsers" WHERE role = 4) THEN
        RAISE EXCEPTION 'A Super Admin already exists';
    END IF;
    UPDATE "AspNetUsers"
       SET role = 4, security_stamp = gen_random_uuid()::text
     WHERE id = target AND role = 3 AND email_confirmed;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Choose an existing confirmed Admin account';
    END IF;
    INSERT INTO "Logs" (time_utc, level, logger, user_name, status, message)
    VALUES (clock_timestamp(), 'Information', 'AdminAccounts', session_user, 'Success',
            format('operator=%s target=%s bootstrap role=Admin->SuperAdmin sessions_revoked=true', session_user, target));
END
$bootstrap$;
COMMIT;
