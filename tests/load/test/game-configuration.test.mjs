import assert from 'node:assert/strict';
import test from 'node:test';
import { addFlags, setChallenge } from '../applib.mjs';

const busy = 'Game configuration capacity is busy; retry shortly';

function fixture(t, respond, importFlags = false) {
  const writes = [];
  let reads = 0;
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    assert.ok(url.endsWith('/api/edit/games/7/challenges/19' + (importFlags ? '/flags' : '')));
    if (init.method === 'GET') {
      assert.equal(++reads, 1);
      return new Response(JSON.stringify({ revision: 8 }));
    }
    assert.equal(init.method, importFlags ? 'POST' : 'PUT');
    writes.push(init.body);
    const [status, title, delay] = respond(writes.length);
    return new Response(JSON.stringify({ title, status }), {
      status,
      headers: delay ? { 'retry-after': delay } : {},
    });
  });
  return writes;
}

const enable = () => setChallenge(7, 19, { isEnabled: true }, {});

test('flag imports retain the same operation and payload on game lock contention', async t => {
  const writes = fixture(t, n => n === 1 ? [503, busy, '1'] : [200, 'ok'], true);
  assert.equal((await addFlags(7, 19, ['fixture'], {})).status, 200);
  assert.equal(writes.length, 2);
  assert.equal(writes[0], writes[1]);
  const request = JSON.parse(writes[0]);
  assert.ok(request.operationId);
  assert.deepEqual(request.flags, [{ flag: 'fixture' }]);
});

test('flag import conflicts are never replayed', async t => {
  const writes = fixture(t, () => [409, 'operation conflict', '1'], true);
  await assert.rejects(addFlags(7, 19, ['fixture'], {}), /addFlags → 409/);
  assert.equal(writes.length, 1);
});

test('configuration contention replays one exact challenge edit after Retry-After', async t => {
  const writes = fixture(t, n => n === 1 ? [503, busy, '1'] : [200, 'ok']);
  const start = performance.now();
  assert.equal((await enable()).status, 200);
  assert.ok(performance.now() - start >= 990);
  assert.equal(writes.length, 2);
  assert.equal(writes[0], writes[1]);
  const edit = JSON.parse(writes[0]);
  assert.ok(edit.operationId);
  assert.equal(edit.expectedRevision, 8);
  assert.equal(edit.isEnabled, true);
});

test('persistent game contention still fails setup after three attempts', async t => {
  const writes = fixture(t, () => [503, busy, '1']);
  await assert.rejects(enable, /setChallenge → 503/);
  assert.equal(writes.length, 3);
  assert.equal(new Set(writes).size, 1);
});

for (const response of [[409, 'revision changed', '1'], [503, 'unavailable', '1'],
  [503, busy], [503, busy, '60']]) {
  test(`configuration setup fails immediately for ${response.join(' ')}`, async t => {
    const writes = fixture(t, () => response);
    await assert.rejects(enable, new RegExp(`setChallenge → ${response[0]}`));
    assert.equal(writes.length, 1);
  });
}
