import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import test from 'node:test'
import { arrive } from '../control-job-fairness/run.mjs'
import { buildGame, builds, distribution, requireProgress, schedule, seconds, summarize } from '../control-job-fairness/model.mjs'
import { jobs, receipts } from '../control-job-fairness/fixture.mjs'

function sample() {
  const rows = [], expected = new Map()
  function record(kind, game, replica, created, start, end) {
    const id = rows.length + 1
    rows.push({ id, kind, game, replica, ok: true, claims: 1,
      createdUs: created * 1000, startUs: start * 1000, endUs: end * 1000,
      queuedMs: start - created, executionMs: end - start, completionMs: end - created,
      underLoad: end < seconds * 1000 })
    expected.set(id, { kind, game })
  }
  for (const [index, challenge] of builds.entries()) {
    const start = index < 2 ? 0 : seconds * 1000 + (index - 2) * 100
    record('ChallengeBuild', buildGame(challenge), 1 + index % 2,
      index < 4 ? 0 : (index - 4) * 6000, start, index < 2 ? seconds * 1000 : start + 100)
  }
  for (const { offsetMs: t, game } of schedule) {
    record('AdReset', game, 1, t, t + 50, t + 180)
    record('VariantGeneration', 3 - game, 2, t, t + 20, t + 25)
  }
  const pressure = schedule.map(({ offsetMs }) => ({ elapsedMs: offsetMs, runningBuilds: 2, waitingBuilds: 3,
    held: true, recovery: { sampleErrors: 0, expired: 0, reclaimed: 0 } }))
  function report() {
    return { pressure, lanes: summarize(rows, expected), dispatchLagMs: distribution(schedule.map(() => 0)) }
  }
  return { rows, report, pressure }
}

test('the two-engine report preserves zero-share lanes and full delay distributions', () => {
  const report = sample().report()
  requireProgress(report)
  const { AdReset, ChallengeBuild } = report.lanes
  assert.equal(AdReset.perReplica[1].completionMs.count, 0)
  assert.equal(AdReset.perGame[0].completedDuringHold, seconds / 2)
  assert.equal(AdReset.queuedMs.p95, 50)
  assert.equal(AdReset.completionMs.p99, 180)
  assert.equal(ChallengeBuild.peak, 2)
  assert.deepEqual(distribution([0, 1, 2, 7]), { count: 4, avg: 2.5, p50: 1, p90: 7, p95: 7, p99: 7, max: 7 })
})

test('a missing receipt, extra claim, bad attribution or overlapping build fails closed', () => {
  for (const alter of [
    rows => rows.pop(), rows => { rows[1].id = rows[0].id }, rows => { rows[0].claims++ },
    rows => { rows[0].ok = false }, rows => { rows[0].replica = null },
    rows => { rows[0].queuedMs = null }, rows => { rows[0].game = 3 },
    rows => { rows[2].startUs-- },
  ]) {
    const { rows, report } = sample()
    alter(rows)
    assert.throws(report)
  }
})

test('progress must overlap a sustained build backlog on both events', () => {
  for (const mutate of [
    ({ rows }) => { for (const r of rows) if (r.game === 2 && r.kind === 'AdReset') r.underLoad = false },
    ({ rows }) => { for (const r of rows) r.replica = 1 },
    ({ pressure }) => { pressure[2].waitingBuilds = 0 },
    ({ pressure }) => { pressure[2].held = false },
    ({ pressure }) => { pressure[4].recovery.sampleErrors++ },
    ({ pressure }) => { pressure.splice(10) },
    ({ rows }) => { rows.at(-1).createdUs -= 900000 },
    ({ rows }) => {
      const last = rows.at(-1)
      last.createdUs -= 900000
      last.queuedMs += 900
      last.completionMs += 900
    },
  ]) {
    const fixture = sample()
    mutate(fixture)
    assert.throws(() => requireProgress(fixture.report()))
  }
})

test('a blocked first insert does not shift later arrivals and slow clocks cannot burst', async () => {
  let time = 0, release
  const wait = async ms => { time += ms }
  const first = new Promise(resolve => { release = resolve })
  const seen = []
  const report = await arrive(0, async item => {
    seen.push(time)
    if (item.offsetMs === 0) await first
    else release()
  }, () => time, wait)
  assert.deepEqual(seen, schedule.map(item => item.offsetMs))
  assert.equal(report.max, 0)
  await assert.rejects(arrive(0, async () => {}, () => 800, async () => {}), /schedule missed/)
  time = 0
  await assert.rejects(arrive(0, async () => { throw new Error('insert failed') }, () => time, wait), /insert failed/)
})

test('warmup and measured resets use separate operations and preserve the expected backend', async () => {
  const resetOperations = new Set(), statements = []
  const sql = async statement => { statements.push(statement); return '[]' }
  const queue = jobs({ sql, literal: value => "'" + value + "'", resetOperations })
  const warm = queue.reset(schedule[0])
  await queue.submit([warm], false)
  const change = queue.reset(schedule[0], 'previous')
  await queue.submit([change])
  assert.equal(queue.expected.size, 1)
  assert.equal(resetOperations.size, 2)
  assert.equal(change.input.expectedBackendId, 'previous')
  assert.notEqual(warm.id, change.id)
  assert.doesNotMatch(statements[0], /INSERT INTO queue_measurements/)
  assert.match(statements[1], /INSERT INTO queue_measurements/)
  assert.throws(() => queue.reset(schedule[0], 'previous'), /duplicate scheduled reset/)
  await receipts(sql)
  assert.match(statements[2], /"alreadyReplaced":false/)
})

test('queue scenario requires explicit isolation, local Redis and an absolute summary path', () => {
  const script = fileURLToPath(new URL('../control-job-shutdown.mjs', import.meta.url))
  const env = { PATH: process.env.PATH, ARCHITECTURE_RUNTIME_BINARY: '/nonexistent/queue-fixture',
    SHUTDOWN_PG_CONTAINER: 'fixture', RSCTF_TEST_DATABASE_URL: 'postgres://fixture@127.0.0.1:5432/fixture',
    RSCTF_SHUTDOWN_DISPOSABLE: '1', RSCTF_QUEUE_DISPOSABLE: '1', RSCTF_TEST_REDIS_URL: 'redis://127.0.0.1' }
  for (const [override, reason] of [
    [{ RSCTF_QUEUE_DISPOSABLE: '' }, /explicit queue fixture acknowledgement/],
    [{ RSCTF_TEST_REDIS_URL: 'redis://outside.invalid' }, /disposable loopback Redis/],
    [{ SUMMARY_JSON: 'relative' }, /absolute SUMMARY_JSON/],
  ]) {
    const result = spawnSync(process.execPath, [script, '--fairness'],
      { encoding: 'utf8', env: { ...env, ...override }, timeout: 5000 })
    assert.equal(result.status, 1)
    assert.match(result.stderr, reason)
  }
})
