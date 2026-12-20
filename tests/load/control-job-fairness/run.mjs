import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { createHash } from 'node:crypto'
import { setTimeout as pause } from 'node:timers/promises'
import { builds, schedule, distribution, requireProgress, summarize } from './model.mjs'
import { seed, identifyEngine, jobs, drain, endpoints, receipts, verifyRuntime } from './fixture.mjs'
import { pressureWindow } from './pressure.mjs'

async function harnessDigest() {
  const digest = createHash('sha256')
  for (const name of ['./run.mjs', './model.mjs', './fixture.mjs', './pressure.mjs',
    '../k6/control-job-fairness.js', '../process-sampler.mjs', '../worker-resource-sampler.mjs',
    '../control-job-shutdown/cleanup.mjs']) {
    digest.update(name).update(await readFile(new URL(name, import.meta.url)))
  }
  return digest.digest('hex')
}

// All arrivals are scheduled against the original monotonic clock. Queueing
// delays and completions are measured independently by the database clock.
export async function arrive(start, submit, now = () => performance.now(), sleep = pause) {
  const writes = new Set()
  const lag = []
  let failure
  try {
    for (const item of schedule) {
      const target = start + item.offsetMs
      await sleep(Math.max(0, target - now()))
      if (failure) throw failure
      assert.ok(writes.size < 4, 'fixture writers saturated')
      const drift = Math.max(0, now() - target)
      assert.ok(drift < 500, 'arrival schedule missed, refusing catch-up burst')
      lag.push(drift)
      const write = submit(item).catch(error => { failure ||= error })
        .finally(() => writes.delete(write))
      writes.add(write)
    }
  } finally { await Promise.all(writes) }
  if (failure) throw failure
  return distribution(lag)
}

export async function measureFairness(context) {
  const { sql, startPeer, buildFixture, enqueue, succeeded, until, observations } = context
  const queue = jobs(context)
  const report = { harnessSha256: await harnessDigest(), pressure: [], verified: false }
  observations.push(report)
  await seed(context)
  // The network role owns capture stop acknowledgements even with VPN and
  // packet capture disabled. Never inject or synthesize that ownership.
  const owner = await startPeer('network')
  await until(async () => (await sql(`SELECT count(*) FROM "TrafficCaptureOwnerState"
    WHERE id=1 AND owner_id IS NOT NULL AND NOT draining AND lease_expires_at > clock_timestamp()`)) === '1',
  'capture owner ready')
  const engines = []
  for (const number of [1, 2]) {
    engines.push(await startPeer('engine'))
    await identifyEngine(sql, number)
  }

  // Seed a real stateless service for each reset. This keeps cold creation
  // out of the measurement and supplies an exact previous backend fence.
  const base = await buildFixture(1)
  base.release()
  const warmup = await enqueue('ChallengeBuild', 1, { challengeId: 1, trigger: 'Manual', attempt: 1 }, base.fingerprint)
  await succeeded(warmup)
  const image = await sql('SELECT build_image_digest FROM "GameChallenges" WHERE id=1')
  assert.match(image, /^sha256:[0-9a-f]{64}$/)
  await sql(`UPDATE "GameChallenges" SET container_image='${image}',build_image_digest='${image}',build_status=1
    WHERE id>=100 AND id<200`)
  await queue.submit(schedule.map(item => queue.reset(item)), false)
  await drain(context, queue.warmup.values())
  const previous = await endpoints(sql)

  const archives = new Map()
  for (const challenge of builds) archives.set(challenge, await buildFixture(challenge))
  const job = challenge => queue.build(challenge, archives.get(challenge))
  // Two global slots, two initial waiters. A local build gate may serialize
  // execution even when two engine tasks have claimed their jobs.
  await queue.submit(builds.slice(0, 4).map(job))
  await until(async () => {
    const active = await sql(`SELECT count(*) FROM "ControlPlaneJobs" JOIN queue_measurements USING(id)
      WHERE status=1 AND kind='ChallengeBuild'`)
    return active === '2' && [...archives.values()].some(f => f.gate.responses.size > 0)
  }, 'two occupied build slots with a Docker build at the barrier', 60_000)

  await pressureWindow(context, [...engines, owner], archives, async start => {
    report.dispatchLagMs = await arrive(start, item => {
      const batch = [queue.reset(item, previous.get(item.service).backend), queue.maintenance(3 - item.game)]
      if (item.build) batch.push(job(item.build))
      return queue.submit(batch)
    })
  }, report)
  await sql('INSERT INTO queue_window VALUES (clock_timestamp())')
  for (const fixture of archives.values()) fixture.release()
  await drain(context, queue.expected.keys())
  report.lanes = summarize(await receipts(sql), queue.expected)
  requireProgress(report)
  await verifyRuntime(context, queue, previous, archives)
  report.verified = true
}
