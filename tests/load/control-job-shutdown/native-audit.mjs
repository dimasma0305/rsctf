import assert from 'node:assert/strict';
import { auditReplicaLabels, validateIsolatedProject } from '../worker-plane.js';

// Select once by the fresh Compose project. Every mutating Docker command uses
// this full ID, even if a name is reused while the app is stopped.
export function requireIsolatedServer(project, serverImage, identity) {
  validateIsolatedProject(project);
  assert.match(project, /^rsctf-worker-e2e-\d+-[0-9a-f]{8}$/);
  const [id, owner, service, image, running] = identity.split('\t');
  assert.match(id, /^[0-9a-f]{64}$/);
  assert.equal(owner, project);
  assert.equal(service, 'rsctf');
  assert.match(serverImage, /^sha256:[0-9a-f]{64}$/);
  assert.equal(image, serverImage);
  assert.equal(running, 'true');
  return id;
}

export function replicaIds(docker, handle, shape) {
  const list = docker(['ps', '--all', '--no-trunc', '--quiet',
    '--filter', `label=io.rsctf.worker.id=${handle.workerId}`]);
  const ids = list.split(/\s+/).filter(Boolean).sort();
  assert.equal(ids.length, shape.replicaCount, 'missing or extra worker replicas');
  const rows = docker(['inspect', '--format', '{{.State.Running}}\t{{json .Config.Labels}}', ...ids]);
  const labels = rows.split('\n').map(row => {
    const [running, metadata] = row.split('\t');
    assert.equal(running, 'true', 'a retired or stopped replica was retained');
    return JSON.parse(metadata);
  });
  assert.ok(auditReplicaLabels(labels, [handle], shape.services).valid, 'replica ownership or shape changed');
  return ids;
}

// Read overlapping short windows, since daemon event retention is finite.
// Both the original and replacement creates must be witnessed.
export function observeCreates(docker, workerId, maximum) {
  let since = Math.floor(Date.now() / 1000) - 1;
  const seen = new Set();
  return expected => {
    const until = Math.floor(Date.now() / 1000) + 1;
    const ids = docker(['events', '--since', String(since), '--until', String(until),
      '--filter', 'type=container', '--filter', 'event=create',
      '--filter', `label=io.rsctf.worker.id=${workerId}`, '--format', '{{.Actor.ID}}']);
    since = until - 2;
    for (const id of ids.split(/\s+/).filter(Boolean)) {
      assert.match(id, /^[0-9a-f]{64}$/);
      seen.add(id);
      assert.ok(seen.size <= maximum, 'duplicate runtime was created');
    }
    assert.deepEqual([...seen].sort(), [...expected].sort(), 'incomplete Docker history or unexpected runtime');
  };
}

// One bounded counter row on the disposable database. Never copy job input,
// owner tokens, worker specifications or observation messages into evidence.
export const counters = `
CREATE TABLE rollout_audit (
  claims integer, early_claims integer, receipts integer,
  generations integer, stale_writes integer, deadline timestamptz
);
INSERT INTO rollout_audit VALUES (0,0,0,0,0,NULL);
CREATE FUNCTION observe_rollout_job() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF NEW.kind = 'WorkloadRollout' THEN
    IF NEW.status=1 AND OLD.lease_token IS DISTINCT FROM NEW.lease_token THEN
      UPDATE rollout_audit SET claims=claims+1, deadline=coalesce(deadline,NEW.lease_expires_at_utc),
        early_claims=early_claims+CASE WHEN deadline>clock_timestamp() THEN 1 ELSE 0 END;
    ELSIF NEW.status IN (2,3,4) AND OLD.status=1 THEN
      UPDATE rollout_audit SET receipts=receipts+1;
    END IF;
  END IF;
  RETURN NULL;
END $$;
CREATE TRIGGER observe_rollout_job AFTER UPDATE ON "ControlPlaneJobs"
  FOR EACH ROW EXECUTE FUNCTION observe_rollout_job();
CREATE FUNCTION observe_rollout_worker() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF OLD.generation<>NEW.generation THEN
    UPDATE rollout_audit SET generations=generations+1;
  END IF;
  IF OLD.assignment_id<>NEW.assignment_id OR OLD.worker_id<>NEW.worker_id
     OR NEW.generation<OLD.generation OR NEW.generation>OLD.generation+1
     OR (NEW.observed_state='Ready' AND NOT EXISTS (
       SELECT 1 FROM "WorkerNodes" WHERE id=NEW.worker_id
       AND session_id IS NOT NULL AND session_epoch=NEW.observed_session_epoch
       AND lease_expires_at>clock_timestamp())) THEN
    UPDATE rollout_audit SET stale_writes=stale_writes+1;
  END IF;
  RETURN NULL;
END $$;
CREATE TRIGGER observe_rollout_worker AFTER UPDATE ON "WorkerWorkloads"
  FOR EACH ROW EXECUTE FUNCTION observe_rollout_worker();`;

export function verifyCounters(audit) {
  assert.equal(audit.claims, 2);
  assert.equal(audit.early_claims, 0);
  assert.equal(audit.receipts, 1);
  assert.equal(audit.generations, 1);
  assert.equal(audit.stale_writes, 0);
  assert.ok(Number.isFinite(audit.gap) && audit.gap >= 0 && audit.gap <= 30_000,
    'receipt must follow the original lease expiry within 30 seconds');
}
