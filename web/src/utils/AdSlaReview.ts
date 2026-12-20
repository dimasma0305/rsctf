import type { AdServiceHistory, AdServiceScope, AdSlaFault, AdSlaPreview, AdSlaReason } from '../Api'
import { record, timestamp, uuid, validJobFinish } from './AdHistoryValidation'

export const slaFaults: readonly AdSlaFault[] = ['PlatformOutage', 'CheckerFault', 'DeliveryFault']
export const isSlaFault = (value: unknown): value is AdSlaFault => slaFaults.some(fault => fault === value)

type Round = AdServiceHistory['rounds'][number]
const statuses = ['Ok', 'Mumble', 'Offline', 'InternalError', 'AdminReset', 'Checking', 'Unchecked']
const reasons = [
  'OrganizerRestart', 'PlatformDelivery', 'PlayerReplacement', 'DeliveryFailed',
  'Unavailable', 'UnexpectedResponse', 'CheckerError',
]
const isRound = (value: unknown): value is Round =>
  record(value) &&
  typeof value.number === 'number' && Number.isSafeInteger(value.number) && value.number > 0 &&
  timestamp(value.startedAt) && (value.checkedAt === null || timestamp(value.checkedAt)) &&
  typeof value.verdict === 'string' && statuses.includes(value.verdict) &&
  (value.reason === null || (typeof value.reason === 'string' && reasons.includes(value.reason))) &&
  typeof value.excluded === 'boolean' && typeof value.canReviewSla === 'boolean' &&
  (value.exclusionReason === null || (isSlaFault(value.exclusionReason) && value.excluded && value.canReviewSla)) &&
  (!value.canReviewSla || (timestamp(value.checkedAt) && value.excluded === isSlaFault(value.exclusionReason))) &&
  typeof value.changesTruncated === 'boolean' && Array.isArray(value.changes) && value.changes.length <= 5 &&
  value.changes.every((change: unknown) => record(change) &&
    (change.kind === 'AdActivate' || change.kind === 'AdRollback' || change.kind === 'AdReset') &&
    timestamp(change.requestedAt) && validJobFinish(change.status, change.finishedAt))

export const parseServiceHistory = (value: unknown, before = Infinity): AdServiceHistory => {
  if (!record(value) || !Array.isArray(value.rounds) || value.rounds.length > 20 || !value.rounds.every(isRound))
    throw new Error('Invalid service history')
  const rounds = value.rounds
  let limit = before
  for (const row of rounds) {
    if (row.number >= limit) throw new Error('Out-of-order round')
    limit = row.number
  }
  if (value.beforeRound !== null && (typeof value.beforeRound !== 'number' || rounds.length === 0 || value.beforeRound !== limit))
    throw new Error('Invalid history cursor')
  return { rounds, beforeRound: value.beforeRound }
}

const isPreview = (value: unknown, scope: AdServiceScope, round: number, reason: AdSlaReason): value is AdSlaPreview =>
  record(value) && value.serviceId === scope.service && value.participationId === scope.participationId &&
  value.challengeId === scope.challengeId && value.round === round && timestamp(value.checkedAt) &&
  (value.verdict === 'Mumble' || value.verdict === 'Offline' || value.verdict === 'InternalError') &&
  value.excluded === (reason !== 'ReviewReversed') && value.previouslyExcluded === !value.excluded &&
  record(value.confirmation) && value.confirmation.reason === reason &&
  uuid(value.confirmation.previewId) && timestamp(value.confirmation.expiresAt)

export const parseSlaPreview = (value: unknown, scope: AdServiceScope, round: number, reason: AdSlaReason) => {
  if (!isPreview(value, scope, round, reason)) throw new Error('The SLA preview does not match this round')
  return value
}

export const parseSlaReceipt = (value: unknown) => {
  if (!record(value) || value.status !== 200) throw new Error('Missing SLA confirmation')
}
