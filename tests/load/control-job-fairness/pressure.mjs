import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { readFile } from 'node:fs/promises'
import { setTimeout as pause } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { processSampler } from '../process-sampler.mjs'
import { parseDockerStats } from '../worker-resource-sampler.mjs'
import { readMetrics, recoverySnapshot } from '../metrics-contract.js'
import { seconds } from './model.mjs'

const execute = promisify(execFile)
const scenario = fileURLToPath(new URL('../k6/control-job-fairness.js', import.meta.url))

async function snapshot(engines, token) {
  return Promise.all(engines.map(async ({ base }) => {
    const response = await fetch(base + '/metrics', { redirect: 'error', signal: AbortSignal.timeout(3000),
      headers: { Authorization: 'Bearer ' + token } })
    assert.equal(response.status, 200)
    const values = readMetrics(await response.text())
    assert.ok(values, 'unexpected exporter response')
    return values
  }))
}

export async function watchPressure({ docker, pgContainer, sql, token }, engines, archives) {
  const hz = Number((await execute('getconf', ['CLK_TCK'])).stdout)
  const daemon = Number((await readFile('/run/docker.pid', 'utf8')).trim())
  assert.equal((await readFile(`/proc/${daemon}/comm`, 'utf8')).trim(), 'dockerd',
    'run on the same host as the disposable Docker daemon')
  const samplers = [...engines.map(engine => engine.child.pid), daemon].map(pid => processSampler(pid, hz))
  const processes = () => Promise.all(samplers.map(sample => sample()))
  await processes()
  const baseline = await snapshot(engines, token)
  return async elapsedMs => {
    const held = [...archives.values()].some(fixture => !fixture.gate.open && fixture.gate.responses.size > 0)
    const [counts, stats, [first, second, network, dockerd], metrics] = await Promise.all([
      sql(`SELECT count(*) FILTER (WHERE kind='ChallengeBuild' AND status=1),
        count(*) FILTER (WHERE kind='ChallengeBuild' AND status=0),
        count(*) FILTER (WHERE kind='AdReset' AND status=1),
        count(*) FILTER (WHERE kind='AdReset' AND status=0),
        count(*) FILTER (WHERE kind='VariantGeneration' AND status=1),
        count(*) FILTER (WHERE kind='VariantGeneration' AND status=0),
        (SELECT count(*) FROM "AdTeamServices" WHERE container_id IS NOT NULL)
        FROM "ControlPlaneJobs" JOIN queue_measurements USING(id)`),
      docker(['stats', '--no-stream', '--format', '{{json .}}', pgContainer]),
      processes(), snapshot(engines, token),
    ])
    const parsed = parseDockerStats(stats.stdout, 'PostgreSQL')
    assert.equal(parsed.errors.length, 0)
    assert.equal(parsed.containers.length, 1)
    const { cpuPercent, memoryBytes } = parsed.containers[0]
    const [runningBuilds, waitingBuilds, runningResets, waitingResets, runningMaintenance,
      waitingMaintenance, publishedServices] = counts.split('|').map(Number)
    const recovery = recoverySnapshot(metrics, baseline)
    const gauge = kind => Math.max(...metrics.map(map => map.get(`control_jobs_oldest_queued_seconds{kind="${kind}"}`)))
    return { elapsedMs, held, runningBuilds, waitingBuilds, runningResets, waitingResets, runningMaintenance,
      waitingMaintenance, publishedServices, recovery, postgres: { cpuPercent, memoryBytes },
      engines: [first, second], network, dockerd, oldestSeconds: {
        build: gauge('ChallengeBuild'), reset: gauge('AdReset'), maintenance: gauge('VariantGeneration'),
      } }
  }
}

// Run outside the scheduling loop. Waiting for a slow Docker stats request or
// a previous receipt here would turn the arrival stream into a closed loop.
export async function pressureWindow(context, engines, archives, dispatch, report) {
  const sample = await watchPressure(context, engines, archives)
  const probe = execute('k6', ['run', '--quiet', '--summary-export', process.env.SUMMARY_JSON, scenario],
    { timeout: 55_000, maxBuffer: 2 ** 20, env: { PATH: process.env.PATH, HOME: process.env.HOME,
      K6_NO_USAGE_REPORT: 'true', ENGINE_1: engines[0].base, ENGINE_2: engines[1].base,
      NETWORK: engines[2].base, RSCTF_METRICS_TOKEN: context.token } }).then(() => true, () => false)
  const start = performance.now() + 1500
  const deadline = start + seconds * 1000
  const sampler = (async () => {
    await pause(Math.max(0, start - performance.now()))
    while (performance.now() < deadline) {
      report.pressure.push(await sample(performance.now() - start))
      await pause(100)
    }
  })()
  // Drain outstanding fixture writes and samplers even if one failed. A failed
  // k6 probe must never leave work running into the next measurement.
  const results = await Promise.allSettled([dispatch(start), sampler, probe])
  for (const result of results) if (result.status === 'rejected') throw result.reason
  assert.ok(results[2].value, 'k6 engine health or exporter contract failed')
  const summary = JSON.parse(await readFile(process.env.SUMMARY_JSON, 'utf8'))
  for (const [endpoint, rate] of [['health', 5], ['metrics', 2]]) {
    for (const replica of [1, 2, 3]) {
      const key = `http_req_duration{endpoint:${endpoint},replica:${replica}}`
      const count = summary.metrics[key]?.count
      assert.ok(count >= seconds * rate, 'insufficient HTTP measurements')
    }
  }
}
