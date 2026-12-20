import assert from 'node:assert/strict'
import test from 'node:test'
import { parseServiceHistory, parseSlaPreview, parseSlaReceipt } from './AdSlaReview'

const scope = { gameId: 19, service: 2, challengeId: 75, participationId: 1 }
const preview = {
  confirmation: { previewId: '9c73d32a-bec8-4567-b3ba-f000826daabc', expiresAt: 1780000120000, reason: 'CheckerFault' },
  serviceId: 2, challengeId: 75, participationId: 1, round: 49,
  verdict: 'Offline', checkedAt: 1780000005000, previouslyExcluded: false, excluded: true,
}

test('review requires the exact team, challenge, service, round, reason and action', () => {
  const parse = (change: object) => parseSlaPreview({ ...preview, ...change }, scope, 49, 'CheckerFault')
  assert.deepEqual(parse({}), preview)
  for (const change of [
    { serviceId: 1 }, { participationId: 2 }, { challengeId: 74 }, { round: 48 },
    { excluded: false }, { previouslyExcluded: true }, { verdict: 'Ok' }, { checkedAt: null },
    { confirmation: { ...preview.confirmation, reason: 'ReviewReversed' } },
    { confirmation: { ...preview.confirmation, expiresAt: null } },
  ]) assert.throws(() => parse(change))
  assert.throws(() => parseSlaReceipt({}))
  assert.throws(() => parseSlaReceipt({ status: 409 }))
  parseSlaReceipt({ status: 200 })
})

test('history requires a descending page, bounded jobs and an explicit manual exemption', () => {
  const row = {
    number: 49, startedAt: 1780000000000, checkedAt: preview.checkedAt,
    verdict: 'Offline', reason: 'Unavailable', excluded: true, exclusionReason: 'CheckerFault',
    canReviewSla: true, changesTruncated: false, changes: [],
  }
  const page = { rounds: [row], beforeRound: 49 }
  assert.deepEqual(parseServiceHistory(page), page)
  assert.throws(() => parseServiceHistory(page, 49))
  assert.throws(() => parseServiceHistory({ ...page, beforeRound: 48 }))
  assert.throws(() => parseServiceHistory({ ...page, rounds: [row, row] }))
  const job = { kind: 'AdRollback', status: 'Running', requestedAt: row.startedAt, finishedAt: null }
  for (const change of [
    { exclusionReason: null }, { exclusionReason: 'unknown' }, { excluded: false },
    { reason: 'untrusted text' }, { changes: Array(6).fill(job) }, { changes: [{ ...job, status: 'Failed' }] },
  ]) assert.throws(() => parseServiceHistory({ ...page, rounds: [{ ...row, ...change }] }))
})
