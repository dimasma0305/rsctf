import assert from 'node:assert/strict';
import test from 'node:test';
import { checkOpenIntegrity, operations, validOpen } from '../shared-open-model.js';

const before = { id: 'one', entry: 'public', backend: 'same', stop: 1000, launches: 1, receipts: 1,
  observations: 1, running: 0, distinctActors: 1 };
const after = { ...before, receipts: before.receipts + operations, observations: 6, stop: 3000, distinctActors: 30 };

test('shared open gate rejects missing replays, extra starts and a sliding observation window', () => {
  checkOpenIntegrity(before, after);
  for (const changed of [
    { receipts: after.receipts + 1 }, { receipts: after.receipts - 1 }, { running: 1 }, { launches: 2 },
    { observations: 1 }, { observations: operations }, { distinctActors: 1 }, { backend: 'duplicate' },
    { stop: before.stop - 1 }, { id: 'two' }, { entry: 'different' },
  ]) assert.throws(() => checkOpenIntegrity(before, { ...after, ...changed }));
});

test('shared open response must identify the same running endpoint and preserve its lease', () => {
  const body = { id: before.id, entry: before.entry, status: 'Running', expectStopAt: before.stop };
  assert.equal(validOpen(body, before), true);
  for (const changed of [
    { id: 'other' }, { entry: 'other' }, { status: 'Pending' }, { expectStopAt: 1 }, { expectStopAt: '3000' },
  ]) assert.equal(validOpen({ ...body, ...changed }, before), false);
});
