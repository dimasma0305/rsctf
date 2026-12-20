import assert from 'node:assert/strict'
import { setTimeout as pause } from 'node:timers/promises'

const leaseMs = 900_000

// Publication and recovery both match the durable lease to the service.
export function adResetScope(serviceId) {
  assert.ok(Number.isSafeInteger(serviceId) && serviceId > 0, 'positive service ID required')
  return `ad-service:${serviceId}`
}

// Evaluate the live lease with the database clock. Return no lease token,
// operation ID or job payload to evidence, even on ownership mismatch.
export async function waitForLease(inspect, { sleep = pause, now = () => performance.now() } = {}) {
  const start = now()
  let checks = 0
  let lastRemaining = Infinity
  while (now() - start <= leaseMs + 10_000 && checks < 200) {
    const { remainingMs, originalOwner, sameDeadline, sameOperation, prematureReceipt } = await inspect()
    checks++
    assert.ok(Number.isFinite(remainingMs) && remainingMs <= leaseMs && remainingMs <= lastRemaining,
      'invalid remaining database lease')
    assert.ok(sameOperation && !prematureReceipt, 'operation changed or completed before expiry')
    if (remainingMs <= 0) {
      assert.ok(checks > 1, 'no observation of the running replacement under the original lease')
      return { leaseChecks: checks, observedLeaseWaitMs: now() - start }
    }
    assert.ok(originalOwner && sameDeadline, 'replacement took over an unexpired lease')
    lastRemaining = remainingMs
    await sleep(Math.min(5000, Math.max(10, Math.ceil(remainingMs))))
  }
  assert.fail('production lease did not expire within its bound')
}
