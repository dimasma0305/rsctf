import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const caddyfile = readFileSync(
  new URL('../../../deploy/Caddyfile', import.meta.url),
  'utf8',
);

const occurrences = (pattern) => [...caddyfile.matchAll(pattern)].length;

test('Caddy refreshes Docker DNS and retries removed replica addresses', () => {
  assert.equal(occurrences(/dynamic a /g), 3);
  assert.equal(occurrences(/^\s*refresh 1s$/gm), 3);
  assert.equal(occurrences(/^\s*resolvers 127\.0\.0\.11$/gm), 3);
  assert.equal(occurrences(/^\s*versions ipv4$/gm), 3);
  assert.equal(occurrences(/^\s*lb_try_duration 3s$/gm), 3);
  assert.equal(occurrences(/^\s*lb_try_interval 100ms$/gm), 3);
  assert.equal(occurrences(/^\s*dial_timeout 500ms$/gm), 3);
  assert.equal(occurrences(/^\s*keepalive 30s$/gm), 1);
  assert.equal(occurrences(/^\s*keepalive off$/gm), 2);
  assert.match(caddyfile, /@mutation method POST PUT PATCH DELETE/);
  assert.ok(caddyfile.indexOf('handle @mutation') < caddyfile.lastIndexOf('handle {'));
});

test('Caddy sends singleton-owned terminal and KotH recovery routes to the network owner', () => {
  const matcher = caddyfile.match(/@network path_regexp network (\S+)/)?.[1];
  assert.ok(matcher, 'network-owner route matcher missing');
  const route = new RegExp(matcher);
  for (const path of [
    '/hub/containerExec',
    '/hub/containerExec/negotiate',
    '/hub/containerExec/games/37',
    '/hub/containerExec/games/37/negotiate',
    '/api/edit/games/17/ad/koth/23/recover',
    '/api/stateful/edit/games/17/ad/koth/23/recover',
  ]) {
    assert.equal(route.test(path), true, path);
  }
  for (const path of [
    '/hub/containerExec/games/0',
    '/hub/containerExec/games/not-a-game',
    '/hub/containerExec/games/37/extra',
    '/api/edit/games/0/ad/koth/23/recover',
    '/api/edit/games/17/ad/koth/0/recover',
    '/api/edit/games/17/ad/koth/23/recover/extra',
  ]) {
    assert.equal(route.test(path), false, path);
  }
  const networkHandle = caddyfile.indexOf('handle @network');
  const mutationHandle = caddyfile.indexOf('handle @mutation');
  assert.ok(networkHandle >= 0 && networkHandle < mutationHandle);
  assert.match(caddyfile.slice(networkHandle, mutationHandle), /handle @network \{\s+import runtime_owner\s+\}/);
  const owner = caddyfile.match(/\(runtime_owner\) \{([\s\S]*?)^\}/m)?.[1];
  assert.match(owner, /dynamic a \{\$RSCTF_NETWORK_UPSTREAM_HOST:rsctf-network\}/);
  assert.match(owner, /^\s*keepalive off$/m);
  assert.match(owner, /import upstream_client_identity/);
});

test('control routing is opt-in and bounded to the lifecycle route families', () => {
  const rules = [...caddyfile.matchAll(/@(\w+Runtime) \{([^}]*?expression[^\n]+\n[\s\S]*?)\n\t\}/g)];
  assert.equal(rules.length, 5);
  const routes = rules.map(([, name, block]) => {
    assert.ok(block.includes('"{$RSCTF_RUNTIME_ROUTING:direct}" == "control"'));
    const start = caddyfile.indexOf('handle @' + name);
    assert.ok(start > 0 && start < caddyfile.indexOf('handle @mutation'));
    assert.match(caddyfile.slice(start), /^handle @\w+Runtime \{\s+import runtime_owner\s+\}/);
    const path = new RegExp(block.match(/path_regexp \w+ (\S+)/)[1]);
    const methods = block.match(/method ([A-Z ]+)/)?.[1].split(' ');
    return (method, url) => (!methods || methods.includes(method)) && path.test(url);
  });
  const owner = (method, url) => routes.some(match => match(method, url));
  for (const [method, path] of [
    ['POST', '/api/game/13/container/5'], ['DELETE', '/api/game/13/container/5'],
    ['POST', '/api/game/13/container/5/extend'], ['POST', '/api/exercise/5/container'],
    ['POST', '/api/Game/13/Ad/Services/42/Reset'], ['POST', '/api/Game/13/Ad/Services/42/Rollback'],
    ['POST', '/api/game/13/ad/challenges/5/patch-revisions/3/activate'],
    ['GET', '/api/game/13/ad/challenges/5/patch-revisions/3/build'],
    ['GET', '/api/admin/config'], ['DELETE', '/api/edit/games/13'], ['DELETE', '/api/team/4'],
    ['DELETE', '/api/admin/teams/5'], ['PUT', '/api/admin/participation/6'],
    ['GET', '/api/admin/builds/images'], ['POST', '/api/admin/repobindings/30/scan'],
    ['PUT', '/api/edit/games/13/challenges/5/patch-starter'],
    ['GET', '/api/edit/games/13/ad/Services/42/Inspector'],
  ]) assert.ok(owner(method, path), method + ' ' + path);
  for (const [method, path] of [
    ['POST', '/api/game/13/container/5/extra'], ['GET', '/api/game/13/scoreboard'],
    ['GET', '/api/team/4'], ['PUT', '/api/edit/games/13'], ['PUT', '/api/admin/config'],
    ['POST', '/api/account/login'], ['GET', '/api/admin/users'], ['GET', '/api/admin/errors'],
    ['GET', '/api/admin/instances/filter-options'], ['GET', '/api/edit/games/13/notices'],
  ]) assert.equal(owner(method, path), false, method + ' ' + path);
});

test('Caddy excludes bearer-bearing hub request URIs from access logs', () => {
  assert.match(caddyfile, /^\s*@hubBearer path \/hub\/\*$/m);
  assert.match(caddyfile, /^\s*log_skip @hubBearer$/m);
});

test('Caddy overwrites client-supplied address headers on every upstream route', () => {
  assert.match(caddyfile, /^\s*header_up X-Real-IP \{remote_host\}$/m);
  assert.match(caddyfile, /^\s*header_up X-Forwarded-For \{remote_host\}$/m);
  assert.match(caddyfile, /^\s*header_up -Forwarded$/m);
  assert.equal(occurrences(/^\s*import upstream_client_identity$/gm), 3);
});
