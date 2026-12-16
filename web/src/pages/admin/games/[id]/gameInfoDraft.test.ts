import assert from 'node:assert/strict'
import test from 'node:test'
import type { GameInfoModel } from '@Api'
import { buildGameInfoUpdatePayload, gameInfoDraftChanged, prepareGameInfoSave } from './gameInfoDraft'

const saved: GameInfoModel = {
  id: 7,
  title: 'Practice event',
  inviteCode: null,
  start: 1_000,
  end: 2_000,
  freeze: null,
  writeupDeadline: 2_000,
  vpnAccessRequired: false,
  vpnPolicyChangeReason: null,
}

const schedule = {
  start: saved.start,
  end: saved.end,
  freeze: saved.freeze ?? null,
  writeupDeadline: saved.writeupDeadline!,
}

test('Overall weights survive unrelated edits and switching to dynamic sends explicit null', () => {
  const overallWeights = { jeopardy: 50, attackDefense: 50, koth: 0 }
  const custom = buildGameInfoUpdatePayload({ ...saved, overallWeights, title: 'Finals' }, schedule, false)
  assert.deepEqual(custom.overallWeights, overallWeights)
  const dynamic = buildGameInfoUpdatePayload({ ...custom, overallWeights: null }, schedule, false)
  assert.equal(gameInfoDraftChanged(custom, dynamic), true)
  assert.equal(prepareGameInfoSave(dynamic, null, () => 'reset').payload.overallWeights, null)
})

test('an unchanged game info form does not become dirty', () => {
  const baseline = buildGameInfoUpdatePayload(
    { ...saved, operationId: 'server-owned-value', serverTime: 1_000 },
    schedule,
    false
  )
  const current = buildGameInfoUpdatePayload({ ...saved, operationId: null, serverTime: 2_000 }, schedule, false)

  assert.equal(gameInfoDraftChanged(current, baseline), false)
  assert.equal('serverTime' in current, false)
  assert.equal('operationId' in current, false)
})

test('restoring blank event copy clears the draft while deleting saved text is an edit', () => {
  for (const field of ['summary', 'content', 'writeupNote'] as const) {
    const blank = { ...saved, [field]: '' }
    const filled = { ...saved, [field]: 'Published text' }
    assert.equal(gameInfoDraftChanged(blank, saved), false)
    assert.equal(gameInfoDraftChanged(filled, saved), true)
    assert.equal(gameInfoDraftChanged(blank, filled), true)
  }
})

test('schedule and ordinary field edits make the form dirty', () => {
  const baseline = buildGameInfoUpdatePayload(saved, schedule, false)
  const rescheduled = buildGameInfoUpdatePayload(saved, { ...schedule, start: 1_500 }, false)
  const renamed = buildGameInfoUpdatePayload({ ...saved, title: 'Renamed event' }, schedule, false)

  assert.equal(gameInfoDraftChanged(rescheduled, baseline), true)
  assert.equal(gameInfoDraftChanged(renamed, baseline), true)
})

test('an unused VPN audit reason does not create a no-op save', () => {
  const baseline = buildGameInfoUpdatePayload(saved, schedule, false)
  const current = buildGameInfoUpdatePayload(
    { ...saved, vpnPolicyChangeReason: 'reason left from a reverted toggle' },
    schedule,
    false
  )

  assert.equal(gameInfoDraftChanged(current, baseline), false)
})

test('a settings save keeps its operation ID for retries and rotates it after an edit', () => {
  let sequence = 0
  const createId = () => `operation-${++sequence}`
  const payload = buildGameInfoUpdatePayload({ ...saved, configurationRevision: 4 }, schedule, false)

  const first = prepareGameInfoSave(payload, null, createId)
  const retry = prepareGameInfoSave(payload, first.operation, createId)
  const changed = prepareGameInfoSave({ ...payload, end: payload.end + 1_000 }, retry.operation, createId)

  assert.equal(first.payload.operationId, 'operation-1')
  assert.equal(first.payload.configurationRevision, 4)
  assert.equal(retry.operation, first.operation)
  assert.equal(retry.payload.operationId, 'operation-1')
  assert.equal(changed.payload.operationId, 'operation-2')
  assert.notEqual(changed.operation, first.operation)
})

test('the AI chat links switch round-trips through the save payload and dirties the form', () => {
  const baseline = buildGameInfoUpdatePayload({ ...saved, aiChatLinksEnabled: false }, schedule, false)
  const enabled = buildGameInfoUpdatePayload({ ...saved, aiChatLinksEnabled: true }, schedule, false)

  assert.equal(baseline.aiChatLinksEnabled, false)
  assert.equal(enabled.aiChatLinksEnabled, true)
  assert.equal(gameInfoDraftChanged(enabled, baseline), true)
  assert.equal(prepareGameInfoSave(enabled, null, () => 'operation').payload.aiChatLinksEnabled, true)
})

test('the required-disclosure switch round-trips independently of the AI chat links switch', () => {
  const enabled = buildGameInfoUpdatePayload(
    { ...saved, aiChatLinksEnabled: true, aiChatLinksRequired: false },
    schedule,
    false
  )
  const required = buildGameInfoUpdatePayload(
    { ...saved, aiChatLinksEnabled: true, aiChatLinksRequired: true },
    schedule,
    false
  )
  // The server stores both flags as given; the requirement is effective only while links are enabled.
  const storedWhileOff = buildGameInfoUpdatePayload(
    { ...saved, aiChatLinksEnabled: false, aiChatLinksRequired: true },
    schedule,
    false
  )

  assert.equal(enabled.aiChatLinksRequired, false)
  assert.equal(required.aiChatLinksRequired, true)
  assert.equal(storedWhileOff.aiChatLinksRequired, true)
  assert.equal(gameInfoDraftChanged(required, enabled), true)
  assert.equal(prepareGameInfoSave(required, null, () => 'operation').payload.aiChatLinksRequired, true)
})

test('the solver uploads switch round-trips through the save payload and dirties the form', () => {
  const baseline = buildGameInfoUpdatePayload({ ...saved, solverUploadsEnabled: false }, schedule, false)
  const enabled = buildGameInfoUpdatePayload({ ...saved, solverUploadsEnabled: true }, schedule, false)

  assert.equal(baseline.solverUploadsEnabled, false)
  assert.equal(enabled.solverUploadsEnabled, true)
  assert.equal(gameInfoDraftChanged(enabled, baseline), true)
  assert.equal(prepareGameInfoSave(enabled, null, () => 'operation').payload.solverUploadsEnabled, true)
})
