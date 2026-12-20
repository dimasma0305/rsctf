import assert from 'node:assert/strict';
import test from 'node:test';
import { checkFixture, checkInventory, checkPeers } from '../image-proxy-observer.mjs';

test('route comparisons require a hidden disposable local fixture in the requested mode', () => {
  const base = { disposable: true, shared: false, vpn: false, capture: false, network: 32 };
  const local = 'http://127.0.0.1:8080';
  checkFixture('link', local, base, 2);
  checkFixture('published', local, { ...base, network: 0 }, 2);
  for (const change of [{ disposable: false }, { shared: true }, { vpn: true }, { capture: true }, { network: 0 }]) {
    assert.throws(() => checkFixture('link', local, { ...base, ...change }, 2));
  }
  assert.throws(() => checkFixture('link', 'https://example.invalid', base, 2));
  assert.throws(() => checkFixture('link', local, base, 33));
  assert.throws(() => checkFixture('auto', local, base, 2));
  assert.throws(() => checkFixture('link', local, { ...base, vpn: null }, 2));
});

test('inventory joins every runtime and receipt and rejects publication or slot reuse', () => {
  const rows = ['a', 'b'].map(key => ({
    id: key.repeat(64), host: '@rsctf-link-' + key, port: 8080, proxy: true, receipt: true,
  }));
  const workloads = rows.map((row, i) => ({
    id: row.id, running: true, publishAll: false, networks: 1, bindings: 0, ports: { '8080/tcp': null },
    link: String(i).repeat(64), linkPort: '8080',
  }));
  assert.equal(checkInventory('link', rows, workloads).length, 2);
  for (const change of [
    { id: workloads[1].id }, { link: workloads[1].link }, { networks: 2 }, { bindings: 1 },
    { ports: { '8080/tcp': [{ HostPort: '2345' }] } }, { publishAll: true }, { running: false },
    { publishAll: undefined }, { ports: null }, { linkPort: '8081' },
  ]) {
    assert.throws(() => checkInventory('link', rows, [{ ...workloads[0], ...change }, workloads[1]]));
  }
  assert.throws(() => checkInventory('link', [{ ...rows[0], receipt: false }, rows[1]], workloads));
  const published = rows.map((row, i) => ({ ...row, host: '172.31.253.1', port: 30400 + i }));
  const baseline = workloads.map((item, i) => ({
    ...item, link: '', linkPort: '', bindings: 1,
    ports: { '8080/tcp': [{ HostIp: published[i].host, HostPort: String(published[i].port) }] },
  }));
  assert.deepEqual(checkInventory('published', published, baseline), []);
  assert.throws(() => checkInventory('published', rows, baseline));
  assert.throws(() => checkInventory('link', rows, baseline));
  assert.throws(() => checkInventory('published', published, workloads));

  const owner = 'c'.repeat(64);
  const peers = workloads.map((workload, i) => workload.link + ' ' + rows[i].id[0] + ' ' + owner);
  const attached = peers.map((peer, i) => peer + ' ' + rows[i].id).join('\n');
  const expired = peers.join('\n');
  assert.equal(checkPeers(rows, workloads, attached), owner);
  assert.equal(checkPeers(rows, workloads, expired, owner), owner);
  for (const wrong of [attached.replace(owner, 'd'.repeat(64)), attached.replace(' a ', ' b '), expired]) {
    assert.throws(() => checkPeers(rows, workloads, wrong));
  }
  for (const wrong of [expired.replace(owner, 'd'.repeat(64)), peers[0], attached]) {
    assert.throws(() => checkPeers(rows, workloads, wrong, owner));
  }
});
