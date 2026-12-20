import assert from 'node:assert/strict';
import test from 'node:test';
import { randomUUID } from 'node:crypto';
import { observeCreates, requireIsolatedServer, verifyCounters } from '../control-job-shutdown/native-audit.mjs';
import { queueRollout, saveRollout, verifyRollout } from '../worker-rollout.mjs';

test('worker interruption is restricted to the generated project, exact image and server ID', () => {
  const project = 'rsctf-worker-e2e-125-12345678';
  const id = '1'.repeat(64);
  const image = 'sha256:' + 'a'.repeat(64);
  const fields = [id, project, 'rsctf', image, 'true'];
  assert.equal(requireIsolatedServer(project, image, fields.join('\t')), id);
  for (const [index, value] of ['1234', 'rsctf', 'db', 'sha256:' + 'b'.repeat(64), 'false'].entries()) {
    const other = [...fields];
    other[index] = value;
    assert.throws(() => requireIsolatedServer(project, image, other.join('\t')));
  }
  assert.throws(() => requireIsolatedServer('rsctf', image, fields.join('\t')));
});

test('Docker event history rejects missing creates and transient duplicate replacements', () => {
  const first = '1'.repeat(64), second = '2'.repeat(64), third = '3'.repeat(64);
  let events = [first];
  const read = observeCreates(() => events.join('\n'), randomUUID(), 2);
  read([first]);
  assert.throws(() => read([first, second]), /incomplete Docker history/);
  events = [first, second];
  read([first, second]);
  events = [second];
  read([first, second]);
  events = [third];
  assert.throws(() => read([first, second]), /duplicate runtime/);
});

test('native recovery rejects stale writes, multiple claims or receipts and early or slow recovery', () => {
  const audit = { claims: 2, early_claims: 0, receipts: 1, generations: 1, stale_writes: 0, gap: 20 };
  verifyCounters(audit);
  for (const fault of [{ claims: 3 }, { early_claims: 1 }, { receipts: 2 }, { generations: 2 },
    { stale_writes: 1 }, { gap: -1 }, { gap: 30_001 }, { gap: null }]) {
    assert.throws(() => verifyCounters({ ...audit, ...fault }));
  }
});

test('rollout saves the current revision and reuses one identity for durable queue admission', async () => {
  const original = globalThis.fetch;
  const identity = 'workload:sha256:' + 'a'.repeat(64);
  const job = { id: randomUUID(), gameId: 1, challengeId: 42, kind: 'WorkloadRollout', status: 'Queued' };
  const calls = [];
  try {
    globalThis.fetch = async (url, options) => {
      const path = new URL(url).pathname;
      calls.push(options.method);
      if (options.method === 'POST') {
        assert.equal(path, '/api/edit/games/1/challenges/42/workload/rollout');
        assert.equal(options.headers['x-rsctf-expected-workload'], identity);
        assert.ok(options.headers['idempotency-key']);
        job.operationId ||= options.headers['idempotency-key'];
        assert.equal(options.headers['idempotency-key'], job.operationId);
        return new Response(JSON.stringify(job), { status: 202 });
      }
      assert.equal(path, '/api/edit/games/1/challenges/42');
      if (options.method === 'GET') return new Response('{"revision":8}');
      const update = JSON.parse(options.body);
      assert.ok(update.operationId);
      assert.equal(update.expectedRevision, 8);
      assert.deepEqual(update.workloadSpec, { services: [] });
      return new Response(JSON.stringify({ workloadIdentity: identity }));
    };
    const saved = await saveRollout(1, 42, { services: [] }, {});
    const queued = await queueRollout(saved, {});
    assert.deepEqual(await queueRollout(saved, {}), queued);
    assert.deepEqual(calls, ['GET', 'PUT', 'POST', 'POST']);
    const result = { matched: 1, updated: 0, alreadyCurrent: 1, stale: 0, failed: 0, incompatible: 0, insufficientCapacity: 0 };
    const completed = { ...queued, result, status: 'Succeeded' };
    verifyRollout(completed, queued, 1, true);
    assert.throws(() => verifyRollout(completed, queued, 1, false));
    for (const change of [{ id: randomUUID() }, { operationId: randomUUID() }, { status: 'Running' },
      { result: { ...result, failed: 1 } }, { result: { ...result, alreadyCurrent: 0 } }]) {
      assert.throws(() => verifyRollout({ ...completed, ...change }, queued, 1, true));
    }
  } finally {
    globalThis.fetch = original;
  }
});
