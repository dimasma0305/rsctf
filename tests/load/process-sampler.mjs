import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

// One sampler per process. A changed Linux start time invalidates the run
// instead of silently joining samples from two unrelated processes.
export function processSampler(pid, hz) {
  assert.ok(Number.isSafeInteger(pid) && pid > 0 && Number.isFinite(hz) && hz > 0)
  let previous
  return async () => {
    const at = performance.now()
    const fields = (await readFile(`/proc/${pid}/stat`, 'utf8')).split(') ')[1].split(' ')
    const ticks = Number(fields[11]) + Number(fields[12])
    const start = fields[19]
    const status = await readFile(`/proc/${pid}/status`, 'utf8')
    const rssBytes = Number(status.match(/^VmRSS:\s+(\d+)/m)[1]) * 1024
    const last = previous
    previous = { at, ticks, start }
    if (!last) return null
    assert.equal(start, last.start, 'sampled process changed')
    const cpuPercent = (ticks - last.ticks) / hz / ((at - last.at) / 1000) * 100
    assert.ok(Number.isFinite(cpuPercent) && cpuPercent >= 0 && rssBytes > 0)
    return { cpuPercent, rssBytes }
  }
}
