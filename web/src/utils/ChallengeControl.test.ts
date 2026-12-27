import assert from 'node:assert/strict'
import test from 'node:test'
import { validControlHistory, validControlPreview } from './ChallengeControl'

const id = 'e85543c5-e328-4bc7-87b9-cb70d270d7d4'
const review = {
  previewId: id, expiresAt: 123456, challengeTitle: 'Example', gameTitle: 'Event',
  currentType: 'StaticContainer', targetType: 'StaticContainer', conversion: null,
}
const points = { settled: 50, projected: 75 }
const row = { teamId: 1, name: 'A', points, next: { settled: 0, projected: 0 }, live: points,
  overall: 50, newOverall: 20, rank: 1, newRank: 2 }

test('accepts bounded score previews and rejects ambiguous or malformed results', () => {
  const result = { ...review, teams: [row] }
  assert.equal(validControlPreview(result), true)
  assert.equal(validControlPreview({ ...result, teams: [row, row] }), false)
  assert.equal(validControlPreview({ ...result, teams: [{ ...row, next: { settled: -1, projected: 0 } }] }), false)
  assert.equal(validControlPreview({ ...result, targetType: 'DynamicContainer' }), false)
  assert.equal(validControlPreview({ ...result, previewId: '' }), false)
})

test('rejects a type change with an active runtime and invalid restore records', () => {
  const conversion = { flagCount: 1, assignedFlags: false, attachment: false, checker: false, starter: false,
    image: true, runtimeCount: 0, transition: false, maintenance: true }
  const change = { ...review, targetType: 'AttackDefense', teams: [], conversion }
  assert.equal(validControlPreview(change), true)
  assert.equal(validControlPreview({ ...change, conversion: { ...conversion, runtimeCount: 1 } }), false)
  const item = { id, actorId: id, reason: 'Correction', action: 'Reset', decidedAt: 1, active: true,
    restorable: true, sourceId: null, previousType: 'StaticAttachment', nextType: 'StaticAttachment' }
  assert.equal(validControlHistory([item]), true)
  assert.equal(validControlHistory([{ ...item, action: 'Delete' }]), false)
  assert.equal(validControlHistory([{ ...item, id: null }]), false)
})
