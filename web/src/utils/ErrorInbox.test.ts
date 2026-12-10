import assert from 'node:assert/strict'
import test from 'node:test'
import { parseDetail } from './ErrorInbox'

test('runtime telemetry accepts only closed lifecycle phase names', () => {
  const detail = (phase: string) => ({
    occurrences: [{ id: 'safe-id', seen: 1, release: '1', gitSha: 'abc', context: {
      gameId: 58, challengeId: 953, operationId: 'operation', lifecyclePhase: phase,
    } }], feedback: [], trend: [],
  })
  for (const phase of ['Create', 'Start', 'NetworkAttach']) {
    assert.equal(parseDetail(detail(phase)).occurrences[0].context.lifecyclePhase, phase)
  }
  assert.throws(() => parseDetail(detail('raw daemon error /private/path')))
})
