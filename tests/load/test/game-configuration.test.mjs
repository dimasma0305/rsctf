import assert from 'node:assert/strict';
import test from 'node:test';
import { setChallenge } from '../applib.mjs';

const busy = 'Game configuration capacity is busy; retry shortly';

function fixture(t, respond) {
  const writes = [];
  let reads = 0;
  t.mock.method(globalThis, 'fetch', async (url, init) => {
    assert.ok(url.endsWith('/api/edit/games/7/challenges/19'));
    if (init.method === 'GET') {
      assert.equal(++reads, 1);
      return new Response(JSON.stringify({ revision: 8 }));
    }
    assert.equal(init.method, 'PUT');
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
