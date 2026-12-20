// Operate only on a running, isolated player fixture. The runner never owns
// teardown, fixture setup, rate-limit exceptions or any production endpoint.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { discover, GAME, LOAD_DATABASE_URL, PG_DATABASE, sql, TARGET } from './lib.mjs';
import { operations, checkOpenIntegrity } from './shared-open-model.js';

assert.equal(process.env.SHARED_OPEN_DISPOSABLE, '1');
assert.match(TARGET, /^http:\/\/127\.0\.0\.1:\d+$/);
const database = LOAD_DATABASE_URL ? new URL(LOAD_DATABASE_URL) : null;
if (database) assert.equal(database.hostname, '127.0.0.1');
assert.match(database ? database.pathname.slice(1) : PG_DATABASE, /(?:^|_)(test|load|acceptance)(?:_|$)/);
assert.match(GAME, /^[1-9]\d{0,8}$/);
assert.match(process.env.CHALLENGE || '', /^[1-9]\d{0,8}$/);
const game = Number(GAME);
const challenge = Number(process.env.CHALLENGE);
assert.match(sql(`SELECT title FROM "Games" WHERE id=${game} AND hidden
  AND start_time_utc<=now() AND end_time_utc>now()+interval '2 minutes'`), /^SHARED-OPEN-LOAD-/);
const teams = Number(sql(`SELECT COUNT(DISTINCT team_id) FROM "Participations" WHERE game_id=${game} AND status=1`));
assert.ok(teams >= 2, 'at least two accepted fixture teams required');

function snapshot() {
  const result = sql(`SELECT jsonb_build_object(
    'id', c.id, 'backend', c.container_id,
    'entry', CASE WHEN c.is_proxy THEN c.id::text
                  ELSE COALESCE(c.public_ip,c.ip)||':'||COALESCE(c.public_port,c.port)::text END,
    'stop', FLOOR(EXTRACT(epoch FROM c.expect_stop_at)*1000)::bigint,
    'running', stats.running, 'launches', stats.launches,
    'receipts', stats.receipts, 'distinctActors', stats.actors, 'observations', stats.observations)
   FROM "GameChallenges" ch JOIN "Containers" c ON c.id=ch.shared_container_id
   CROSS JOIN LATERAL (
     SELECT COUNT(*) FILTER (WHERE state='Running') AS running,
            COUNT(*) FILTER (WHERE runtime_started) AS launches,
            COUNT(*) FILTER (WHERE state='Succeeded') AS receipts,
            COUNT(DISTINCT actor_user_id) FILTER (WHERE state='Succeeded') AS actors,
            COUNT(*) FILTER (WHERE state='Succeeded' AND
                (runtime_started OR publication_id::text <> (result->>'id'))) AS observations
       FROM "PlayerContainerOperations"
      WHERE game_id=ch.game_id AND challenge_id=ch.id AND participation_id IS NULL AND intent='Create'
   ) stats
   WHERE ch.game_id=${game} AND ch.id=${challenge} AND ch."Type"=1 AND ch.enable_shared_container
     AND ch.is_enabled AND ch.review_status=0 AND c.status=1 AND c.expect_stop_at>now()`);
  assert.ok(result, 'pre-open a running shared fixture instance');
  return JSON.parse(result);
}

const before = snapshot();
assert.equal(before.running, 0);
const tokens = discover().tokens;
assert.ok(tokens.length >= operations / 2, 'use at least 30 isolated players to preserve session budgets');
const requests = Array.from({ length: operations }, (_, i) => ({
  token: tokens[i % tokens.length], operation: randomUUID(),
}));
const summary = resolve(process.env.SUMMARY_JSON || 'shared-open-summary.json');
const directory = mkdtempSync(join(tmpdir(), 'rsctf-shared-open-'));
const file = join(directory, 'inputs.json');
const waiters = [];
let missed = 0;
try {
  const expected = { id: before.id, entry: before.entry, stop: before.stop };
  writeFileSync(file, JSON.stringify({ game, challenge, requests, expected }), { mode: 0o600 });
  const child = spawn('k6', ['run', '--summary-export', summary, new URL('./k6/shared-open.js', import.meta.url).pathname], {
    stdio: 'inherit', env: { PATH: process.env.PATH, HOME: process.env.HOME, TARGET, SHARED_OPEN_FIXTURE: file },
  });
  const timer = setInterval(() => {
    try {
      const count = Number(sql(`SELECT COUNT(*) FROM pg_stat_activity WHERE datname=current_database()
        AND pid<>pg_backend_pid() AND wait_event_type='Lock'`));
      if (!Number.isSafeInteger(count)) throw new Error('missing waiter sample');
      waiters.push(count);
    } catch { missed++; }
  }, 500);
  let status;
  try {
    status = await new Promise((accept, reject) => {
      child.once('error', reject);
      child.once('close', accept);
    });
  } finally {
    clearInterval(timer);
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM');
  }
  const after = snapshot();
  const evidence = {
    samples: waiters.length, missed, peakWaiters: Math.max(0, ...waiters),
    samplesWithWaiters: waiters.filter(n => n > 0).length,
    launches: after.launches - before.launches, observations: after.observations - before.observations,
    receipts: after.receipts - before.receipts, samePublication: after.id === before.id && after.backend === before.backend,
    leaseDeltaMs: after.stop - before.stop, active: after.running,
  };
  writeFileSync(summary + '.integrity.json', JSON.stringify(evidence, null, 2));
  assert.equal(missed, 0);
  assert.ok(waiters.length >= 30);
  checkOpenIntegrity(before, after);
  assert.equal(status, 0);
} finally {
  rmSync(directory, { recursive: true, force: true });
}
