import { ChallengeType, type ChallengeControlPreview, type ChallengeScoreDecision } from '@Api'

const record = (item: unknown): item is Record<string, unknown> =>
  !!item && typeof item === 'object' && !Array.isArray(item)
const uuid = (item: unknown) => typeof item === 'string' &&
  /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(item)
const count = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
const score = (value: unknown): value is number =>
  typeof value === 'number' && Number.isFinite(value) && value >= 0
const points = (item: unknown) => record(item) && score(item.settled) && score(item.projected)
const kind = (value: unknown) => Object.values(ChallengeType).some(type => type === value)

export function validControlHistory(rows: unknown): rows is ChallengeScoreDecision[] {
  return Array.isArray(rows) && rows.length <= 25 && rows.every(item => record(item) &&
    uuid(item.id) && uuid(item.actorId) && kind(item.previousType) && kind(item.nextType) &&
    count(item.decidedAt) && typeof item.reason === 'string' &&
    typeof item.action === 'string' && ['Reset', 'Restore', 'Live', 'ChangeType'].includes(item.action) &&
    typeof item.active === 'boolean' && typeof item.restorable === 'boolean' &&
    (item.sourceId === null || uuid(item.sourceId)))
}

export function validControlPreview(data: unknown): data is ChallengeControlPreview {
  if (!record(data) || !uuid(data.previewId) || !count(data.expiresAt) ||
      typeof data.gameTitle !== 'string' || typeof data.challengeTitle !== 'string' ||
      !kind(data.currentType) || !kind(data.targetType) ||
      !Array.isArray(data.teams) || data.teams.length > 500) return false
  const conversion = data.conversion
  if (data.currentType === data.targetType ? conversion !== null :
      !record(conversion) || !count(conversion.flagCount) || conversion.runtimeCount !== 0 ||
      conversion.transition !== false ||
      !['assignedFlags', 'image', 'attachment', 'checker', 'starter', 'maintenance']
        .every(key => typeof conversion[key] === 'boolean')) return false
  const ids = new Set<number>()
  for (const team of data.teams) {
    if (!record(team) || !count(team.teamId) || !team.teamId || ids.has(team.teamId) ||
        typeof team.name !== 'string' || !points(team.points) || !points(team.next) ||
        !points(team.live) || !score(team.overall) || team.overall > 100 ||
        !score(team.newOverall) || team.newOverall > 100 ||
        !count(team.rank) || !count(team.newRank)) return false
    ids.add(team.teamId)
  }
  return true
}
