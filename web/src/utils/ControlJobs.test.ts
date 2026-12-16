import assert from 'node:assert/strict'
import test from 'node:test'

import api from '@Api'
import { controlJobResultCount, recoverAdServiceJob } from './ControlJobs'

test('service job recovery keeps the original failure unless the same action was accepted', async () => {
  const original = api.game.gameAdResetJobByOperation
  const controller = new AbortController()
  const operation = crypto.randomUUID()
  const failure = { response: { status: 503, data: { title: 'Deployment busy' } } }
  const job = { kind: 'AdActivate', scopeKey: 'ad-service:91', gameId: 1 }
  const recover = (cause: unknown) => recoverAdServiceJob(cause, 1, 91, operation, 'AdActivate', controller.signal)
  let calls = 0
  try {
    api.game.gameAdResetJobByOperation = (async () => {
      calls++
      throw new Error('Reset job not found')
    }) as typeof original
    await assert.rejects(recover(failure), error => error === failure)
    const conflict = { status: 409 }
    await assert.rejects(recover(conflict), error => error === conflict)
    assert.equal(calls, 1)
    for (const other of [{ kind: 'AdReset' }, { scopeKey: 'ad-service:92' }, { gameId: 2 }]) {
      api.game.gameAdResetJobByOperation = (async () => ({ data: { ...job, ...other } })) as typeof original
      await assert.rejects(recover(failure), error => error === failure)
    }
    api.game.gameAdResetJobByOperation = (async () => {
      calls++
      return { data: job }
    }) as typeof original
    assert.equal(await recover(new Error('Lost response')), job)
    controller.abort()
    await assert.rejects(recover(failure), error => error === failure)
    assert.equal(calls, 2)
  } finally {
    api.game.gameAdResetJobByOperation = original
  }
})

test('control-job result counts reject malformed server values', () => {
  const base = {
    id: crypto.randomUUID(),
    kind: 'test',
    scopeKey: 'game:1',
    gameId: 1,
    operationId: crypto.randomUUID(),
    fingerprint: 'a'.repeat(64),
    status: 'Succeeded' as const,
    progressCurrent: 1,
    progressTotal: 1,
    requestedGeneration: 1,
    cancellationRequested: false,
    createdAtUtc: 1,
    updatedAtUtc: 1,
  }
  assert.equal(controlJobResultCount({ ...base, result: { generated: 4 } }, 'generated'), 4)
  assert.equal(controlJobResultCount({ ...base, result: { generated: '4' } }, 'generated'), 0)
  assert.equal(controlJobResultCount({ ...base, result: null }, 'generated'), 0)
})
