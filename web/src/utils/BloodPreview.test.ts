import assert from 'node:assert/strict'
import test from 'node:test'
import { bonusExpired, bonusWait, validPreview } from './BloodPreview'

test('bonus confirmation waits for the shared preview budget to refill', () => {
  assert.equal(bonusWait(null, 0), 0)
  assert.equal(bonusWait(500, 500), 10)
  assert.equal(bonusWait(500, 10499), 1)
  assert.equal(bonusWait(500, 10500), 0)
})

test('a bonus confirmation requires the complete server preview', () => {
  const team = { teamId: 1, name: 'Team', points: 105, newPoints: 100, overall: 99, newOverall: 98, rank: 1, newRank: 1 }
  const preview = { previewId: '95d4e60d-e183-4d24-abfb-628c41a39b8b', teams: [team], bloodBonus: 52459530, expiresAt: 120_000 }
  assert.equal(validPreview(preview), true)
  assert.equal(bonusExpired(preview, 119_999), false)
  assert.equal(bonusExpired(preview, 120_000), true)
  assert.equal(validPreview({ ...preview, teams: [] }), true)
  assert.equal(validPreview({ ...preview, teams: [{ ...team, rank: 0, newRank: 0 }] }), true)
  assert.equal(validPreview({ ...preview, expiresAt: undefined }), false)
  assert.equal(validPreview({ ...preview, bloodBonus: 2 ** 30 }), false)
  assert.equal(validPreview({ ...preview, teams: [team, team] }), false)
  for (const invalid of [{ rank: -1 }, { newRank: 2 }, { teamId: 0 }, { points: 2 ** 53 }, { newPoints: 106 }]) {
    assert.equal(validPreview({ ...preview, teams: [{ ...team, ...invalid }] }), false)
  }
  assert.equal(validPreview({ ...preview, previewId: '' }), false)
  assert.equal(validPreview({ ...preview, teams: [{ ...team, newOverall: NaN }] }), false)
  assert.equal(validPreview({ ...preview, teams: [{ ...team, newPoints: null }] }), false)
})
