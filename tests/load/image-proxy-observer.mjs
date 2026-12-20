// Read-only companion to the existing image-storage first-start workload.
// Compare two fresh disposable events. Never inspect process arguments,
// application environment, request bodies or challenge output.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { setTimeout as pause } from 'node:timers/promises';
import { promisify } from 'node:util';
import { processSampler } from './process-sampler.mjs';

const execute = promisify(execFile);
const id = /^[0-9a-f]{64}$/;
async function command(name, args) {
  const { stdout } = await execute(name, args, { timeout: 5000, maxBuffer: 1024 * 1024 });
  return stdout.trim();
}

export function checkFixture(route, target, fixture, users) {
  assert.ok(['published', 'link'].includes(route));
  assert.match(target, /^http:\/\/127\.0\.0\.1:\d+$/);
  assert.equal(fixture.disposable, true);
  for (const field of ['shared', 'vpn', 'capture']) assert.equal(fixture[field], false);
  assert.equal(fixture.network, route === 'link' ? 32 : 0);
  assert.ok(Number.isSafeInteger(users) && users >= 2 && users <= 32);
}

export function checkInventory(route, rows, workloads) {
  assert.ok(['link', 'published'].includes(route));
  assert.ok(rows.length > 1);
  assert.equal(rows.length, workloads.length);
  const remaining = new Map(rows.map(row => [row.id, row]));
  assert.equal(remaining.size, rows.length);
  const links = new Set();
  for (const workload of workloads) {
    const row = remaining.get(workload.id);
    assert.ok(row && id.test(row.id) && row.proxy === true && row.receipt === true);
    assert.equal(workload.running, true);
    assert.equal(workload.publishAll, false);
    assert.ok(Number.isSafeInteger(row.port) && row.port > 0 && row.port <= 65535);
    assert.equal(workload.networks, 1);
    assert.ok(workload.ports && typeof workload.ports === 'object' && !Array.isArray(workload.ports));
    const bindings = Object.values(workload.ports).flat().filter(entry => entry !== null);
    if (route === 'link') {
      assert.match(row.host, /^@rsctf-link-[\w-]+$/);
      assert.match(workload.link, id);
      assert.equal(workload.linkPort, String(row.port));
      assert.equal(bindings.length, 0);
      assert.equal(workload.bindings, 0);
      links.add(workload.link);
    } else {
      assert.equal(workload.link, '');
      assert.equal(workload.linkPort, '');
      assert.equal(workload.bindings, 1);
      assert.match(row.host, /^(10\.|172\.(1[6-9]|2\d|3[01])\.|192\.168\.)/);
      assert.equal(bindings.length, 1);
      assert.equal(bindings[0].HostIp, row.host);
      assert.equal(Number(bindings[0].HostPort), row.port);
    }
    remaining.delete(workload.id);
  }
  assert.equal(remaining.size, 0);
  if (route === 'link') assert.equal(links.size, rows.length);
  return [...links];
}

// The same owner must remain on every link, including after ordinary expiry.
// Keep all raw runtime and network identities out of the report.
export function checkPeers(rows, workloads, listing, owner) {
  const hosts = new Map(rows.map(row => [row.id, row.host]));
  const expected = new Map(workloads.map(workload => [workload.link, workload.id]));
  let proxyId = owner;
  for (const line of listing.split('\n')) {
    const [link, name, ...peers] = line.trim().split(/\s+/);
    const workload = expected.get(link);
    assert.ok(workload && hosts.get(workload) === '@rsctf-link-' + name);
    assert.equal(peers.length, owner ? 1 : 2);
    if (!owner) assert.ok(peers.includes(workload));
    const proxy = peers.find(peer => peer !== workload);
    assert.ok(proxy && id.test(proxy) && !hosts.has(proxy));
    proxyId ??= proxy;
    assert.ok(proxy === proxyId);
    expected.delete(link);
  }
  assert.equal(expected.size, 0);
  return proxyId;
}

async function host() {
  const [names, count] = await Promise.all([
    command('ps', ['-e', '-o', 'comm=']),
    readFile('/proc/sys/net/netfilter/nf_conntrack_count', 'utf8'),
  ]);
  const processes = names.split('\n').map(s => s.trim()).filter(Boolean);
  assert.match(count.trim(), /^\d+$/);
  return { processes: processes.length, proxies: processes.filter(s => s === 'docker-proxy').length,
    conntrack: Number(count) };
}

export async function observeProxy(route, challenge, users, sql) {
  assert.ok(Number.isSafeInteger(challenge) && challenge > 0);
  assert.ok(!process.env.DOCKER_HOST && !process.env.DOCKER_CONTEXT,
    'use the local default Docker daemon');
  const docker = args => command('docker', ['--host', 'unix:///var/run/docker.sock', ...args]);
  const pid = Number(await readFile('/run/docker.pid', 'utf8'));
  const hz = Number(await command('getconf', ['CLK_TCK']));
  const sampleProcess = processSampler(pid, hz);
  assert.equal((await readFile(`/proc/${pid}/comm`, 'utf8')).trim(), 'dockerd');
  const version = await docker(['version', '--format', '{{.Server.Version}}']);
  const before = await host();
  await sampleProcess();

  const active = () => JSON.parse(sql(`SELECT COALESCE(json_agg(json_build_object(
    'id', c.container_id, 'host', c.ip, 'port', c.port, 'proxy', c.is_proxy,
    'receipt', (SELECT count(*)=1 FROM "PlayerContainerOperations" op
       WHERE op.challenge_id=i.challenge_id AND op.participation_id=i.participation_id
         AND op.intent='Create' AND op.state='Succeeded' AND op.backend_id=c.container_id
         AND op.result->>'id'=c.id::text)
    )), '[]') FROM "GameInstances" i JOIN "Containers" c ON i.container_id=c.id
    WHERE i.challenge_id=${challenge}`));
  const format = '{"id":{{json .Id}},"running":{{.State.Running}},"publishAll":{{.HostConfig.PublishAllPorts}},' +
    '"networks":{{len .NetworkSettings.Networks}},"bindings":{{with .HostConfig.PortBindings}}{{len .}}{{else}}0{{end}},' +
    '"ports":{{json .NetworkSettings.Ports}},"link":{{json (or (index .Config.Labels "rsctf.proxy-link.id") "")}},' +
    '"linkPort":{{json (or (index .Config.Labels "rsctf.proxy-link.port") "")}}}';
  const peers = links => docker(['network', 'inspect', '--format',
    '{{.Id}} {{.Name}} {{range $id, $entry := .Containers}}{{$id}} {{end}}', ...links]);
  return {
    async sample() {
      return { ...await host(), daemon: await sampleProcess() };
    },
    async audit(digest) {
      assert.match(digest, /^sha256:[a-f0-9]{64}$/);
      const runtimeIds = async () => (await docker(['ps', '--all', '--quiet', '--no-trunc',
        '--filter', 'label=rsctf.managed', '--filter', 'ancestor=' + digest])).split('\n').filter(Boolean);
      const rows = active();
      assert.equal(rows.length, users);
      const ids = await runtimeIds();
      assert.ok(ids.length === users && ids.every(value => id.test(value)), 'unexpected runtime count');
      const details = await docker(['inspect', '--type', 'container', '--format', format, ...ids]);
      const workloads = details.split('\n').map(line => JSON.parse(line));
      const links = checkInventory(route, rows, workloads);
      const owner = links.length ? checkPeers(rows, workloads, await peers(links)) : null;
      const live = await host();
      // Use the ordinary reaper. Missing cleanup is a failed run. Leave all
      // recovery decisions to the isolated fixture owner.
      const started = performance.now();
      while ((await runtimeIds()).length || active().length) {
        assert.ok(performance.now() - started < 15 * 60_000, 'timed out waiting for natural expiry');
        await pause(2000);
      }
      if (links.length) {
        checkPeers(rows, workloads, await peers(links), owner);
      }
      assert.equal(Number(await readFile('/run/docker.pid', 'utf8')), pid);
      await sampleProcess();
      const after = await host();
      assert.equal(after.proxies, before.proxies, 'unexpected retained proxy processes');
      return { route, version, before, live, after, users, remaining: 0, expiryWaitMs: performance.now() - started };
    },
  };
}
