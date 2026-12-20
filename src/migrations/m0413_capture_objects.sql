-- Existing rows are working files. Only an explicit writer close can mark
-- one ready. Never infer that from mtime during a scan or an owner change.
ALTER TABLE "TrafficCaptureFiles"
    ADD COLUMN IF NOT EXISTS closed_id UUID,
    ADD COLUMN IF NOT EXISTS publish_after_utc TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS local_file_id INTEGER REFERENCES "Files"(id) ON DELETE RESTRICT;

CREATE UNIQUE INDEX IF NOT EXISTS ux_capture_closed_identity
    ON "TrafficCaptureFiles" (closed_id) WHERE closed_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_capture_object_retry
    ON "TrafficCaptureFiles" (publish_after_utc, closed_id)
    WHERE local_file_id IS NULL AND publish_after_utc IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_capture_object_owner
    ON "TrafficCaptureFiles" (local_file_id) WHERE local_file_id IS NOT NULL;

-- Explicit deletion, rotation and game retention all delete inventory rows.
-- Keep a zero-count tombstone for the ordinary fenced blob sweeper. Storage
-- I/O never runs under the inventory transaction.
CREATE OR REPLACE FUNCTION rsctf_release_capture_object()
RETURNS TRIGGER LANGUAGE plpgsql AS $function$
BEGIN
    UPDATE "Files" SET reference_count = GREATEST(reference_count - 1, 0)
     WHERE id = OLD.local_file_id;
    RETURN NULL;
END
$function$;

DROP TRIGGER IF EXISTS tr_capture_release_object ON "TrafficCaptureFiles";
CREATE TRIGGER tr_capture_release_object
    AFTER DELETE ON "TrafficCaptureFiles"
    FOR EACH ROW WHEN (OLD.local_file_id IS NOT NULL)
    EXECUTE FUNCTION rsctf_release_capture_object();
