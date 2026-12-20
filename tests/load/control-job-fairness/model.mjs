import assert from 'node:assert/strict'

// One reset and one maintenance job each second. Reversing the maintenance
// order avoids systematically favoring the same event. Build work stays queued.
export const seconds = 30
export const slots = { ChallengeBuild: 2, AdReset: 2, VariantGeneration: 1 }
export const schedule = Array.from({ length: seconds }, (_, index) => ({
  offsetMs: index * 1000,
  service: 100 + index,
  game: 1 + index % 2,
  build: index % 6 === 0 ? 300 + index / 6 : null,
}))
export const builds = [201, 202, 203, 204, ...schedule.flatMap(row => row.build ? [row.build] : [])]
export const buildGame = challenge => 1 + challenge % 2

export function distribution(values) {
  if (!values.length) return { count: 0 }
  assert.ok(values.every(n => Number.isFinite(n) && n >= 0), 'missing or negative timing')
  const sorted = [...values].sort((a, b) => a - b)
  const percentile = p => sorted[Math.ceil(p * sorted.length / 100) - 1]
  return { count: values.length, avg: values.reduce((a, b) => a + b, 0) / values.length,
    p50: percentile(50), p90: percentile(90), p95: percentile(95), p99: percentile(99), max: sorted.at(-1) }
}

function group(rows) {
  return {
    queuedMs: distribution(rows.map(item => item.queuedMs)),
    executionMs: distribution(rows.map(item => item.executionMs)),
    completionMs: distribution(rows.map(item => item.completionMs)),
    completedDuringHold: rows.filter(row => row.underLoad).length,
  }
}

// Include zero-share workers. Postgres attributes the claim, never the
// submitter or final observer. A receipt arriving after release is not
// evidence that the lane was progressing under build pressure.
export function summarize(rows, expected) {
  assert.equal(rows.length, expected.size, 'missing or duplicate receipt')
  const unique = new Set()
  for (const row of rows) {
    const planned = expected.get(row.id)
    assert.ok(planned && !unique.has(row.id), 'unknown or duplicate job')
    unique.add(row.id)
    assert.equal(row.kind, planned.kind)
    assert.equal(row.game, planned.game)
    assert.equal(row.ok, true, 'unsuccessful job or stale operation')
    assert.equal(row.claims, 1, 'job was skipped or reclaimed')
    assert.ok([1, 2].includes(row.replica), 'unattributed executor')
    assert.ok([row.createdUs, row.startUs, row.endUs].every(Number.isSafeInteger))
    assert.ok(row.startUs >= row.createdUs && row.endUs >= row.startUs, 'timestamps out of order')
    assert.ok([row.queuedMs, row.executionMs, row.completionMs].every(Number.isFinite))
    assert.ok(Math.abs(row.queuedMs - (row.startUs - row.createdUs) / 1000) < 0.01
      && Math.abs(row.executionMs - (row.endUs - row.startUs) / 1000) < 0.01,
    'receipt durations differ from committed timestamps')
    assert.ok(Math.abs(row.queuedMs + row.executionMs - row.completionMs) < 0.01, 'inconsistent timing')
  }
  const result = {}
  for (const [kind, cap] of Object.entries(slots)) {
    const lane = rows.filter(row => row.kind === kind)
    assert.ok(lane.length, 'empty lane')
    // Check all committed intervals. A periodic sampler alone misses bursts.
    const events = lane.flatMap(row => [[row.startUs, 1], [row.endUs, -1]])
      .sort(([a, x], [b, y]) => a - b || x - y)
    let active = 0, peak = 0
    for (const [time, increment] of events) {
      assert.ok(Number.isSafeInteger(time))
      active += increment
      assert.ok(active >= 0 && active <= cap, 'invalid claim overlap')
      peak = Math.max(peak, active)
    }
    const perGame = [1, 2].map(game => group(lane.filter(row => row.game === game)))
    const perReplica = [1, 2].map(replica => group(lane.filter(row => row.replica === replica)))
    const arrivals = lane.map(row => row.createdUs).sort((a, b) => a - b)
    const interarrivalMs = distribution(arrivals.slice(1).map((time, index) => (time - arrivals[index]) / 1000))
    result[kind] = { ...group(lane), peak, perGame, perReplica, interarrivalMs,
      shortestIntervalMs: Math.min(...arrivals.slice(1).map((time, index) => (time - arrivals[index]) / 1000)) }
  }
  return result
}

export function requireProgress(report) {
  const { lanes, pressure, dispatchLagMs } = report
  assert.ok(dispatchLagMs.count === seconds && dispatchLagMs.max < 500, 'fixed arrival schedule missed')
  assert.ok(pressure.length >= 5 && pressure.every(row =>
    row.runningBuilds === slots.ChallengeBuild && row.waitingBuilds > 0 && row.held),
  'sustained build pressure not established')
  assert.ok(pressure.at(-1).elapsedMs - pressure[0].elapsedMs >= (seconds - 5) * 1000,
    'insufficient overlap between observations and load')
  assert.equal(lanes.ChallengeBuild.peak, slots.ChallengeBuild)
  assert.equal(lanes.ChallengeBuild.completionMs.count, builds.length)
  assert.ok(pressure.every(sample => sample.recovery.sampleErrors === 0
    && sample.recovery.expired === 0 && sample.recovery.reclaimed === 0), 'unexpected job or exporter recovery')
  assert.equal(lanes.ChallengeBuild.completedDuringHold, 0, 'a held build completed early')
  for (const kind of ['AdReset', 'VariantGeneration']) {
    assert.equal(lanes[kind].completionMs.count, seconds)
    assert.ok(lanes[kind].shortestIntervalMs > 500
      && lanes[kind].interarrivalMs.max < 1500 && lanes[kind].interarrivalMs.avg >= 950
      && lanes[kind].interarrivalMs.avg <= 1050, 'durable arrival rate drifted')
    for (const game of lanes[kind].perGame) {
      assert.equal(game.completionMs.count, seconds / 2)
      assert.ok(game.completedDuringHold > 0, 'one game starved until build release')
    }
  }
  for (const replica of [0, 1]) {
    assert.ok(Object.values(lanes).some(lane => lane.perReplica[replica].completionMs.count > 0),
      'an engine took no work')
  }
}
