const count = (value: unknown): number => {
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0) throw new Error('Invalid activity count')
  return value
}

const timestamp = (value: unknown): number => {
  const millis = count(value)
  if (millis > 8.64e15) throw new Error('Invalid activity time')
  return millis
}

export const activityPageSize = 20

function observation(row: unknown) {
  if (!row || typeof row !== 'object' || !('username' in row) ||
      !(row.username === null || typeof row.username === 'string') ||
      !('firstSeen' in row) || !('lastSeen' in row) || !('estimatedHits' in row)) {
    throw new Error('Invalid observation')
  }
  const firstSeen = timestamp(row.firstSeen)
  const lastSeen = timestamp(row.lastSeen)
  if (lastSeen < firstSeen) throw new Error('Invalid observation time')
  return { username: row.username, firstSeen, lastSeen, estimatedHits: count(row.estimatedHits) }
}

const kinds = ['verified', 'sessionOnly', 'unverified', 'anonymous', 'invalid', 'legacy', 'protocol', 'sampled'] as const

function attribution(value: unknown) {
  const result = kinds.find((key) => key === value)
  if (!result) throw new Error('Invalid attribution')
  return result
}

function optionalLabel(value: unknown): string | null {
  if (value === null || typeof value === 'string') return value
  throw new Error('Invalid label')
}

function source(row: unknown) {
  if (!row || typeof row !== 'object' || !('key' in row) || typeof row.key !== 'string' ||
      !/^[a-f0-9]{32}$/.test(row.key) || !('sourceLabel' in row) ||
      !(row.sourceLabel === null || (typeof row.sourceLabel === 'string' && /^[a-f0-9]{12}$/.test(row.sourceLabel))) ||
      !('activeMinutes' in row) || count(row.activeMinutes) > 1440 ||
      !('attribution' in row) || !('ipHint' in row) || !('sessionOwner' in row) ||
      !('shared' in row) || typeof row.shared !== 'boolean' ||
      !('teams' in row) || !Array.isArray(row.teams) || row.teams.length > 3) {
    throw new Error('Invalid activity source')
  }
  const info = observation(row)
  const kind = attribution(row.attribution)
  const sessionOwner = optionalLabel(row.sessionOwner)
  if ((kind !== 'verified' && (info.username !== null || row.teams.length)) ||
      (kind !== 'sessionOnly' && sessionOwner !== null)) throw new Error('Inconsistent attribution')
  return {
    ...info, key: row.key, sourceLabel: row.sourceLabel, activeMinutes: count(row.activeMinutes),
    attribution: kind, ipHint: optionalLabel(row.ipHint), sessionOwner, shared: row.shared,
    teams: row.teams.map((team: unknown) => {
      if (typeof team !== 'string') throw new Error('Invalid team')
      return team
    }),
  }
}

export type ActivitySource = ReturnType<typeof source>

export function reportedClient(agent: string | null) {
  if (!agent) return ''
  const browser = /Edg(?:A|iOS)?\//.test(agent) ? 'Edge'
    : /(?:Firefox|FxiOS)\//.test(agent) ? 'Firefox'
    : /OPR\//.test(agent) ? 'Opera'
    : /(?:Chrome|CriOS)\//.test(agent) ? 'Chrome'
    : /Safari\//.test(agent) ? 'Safari' : ''
  const os = /Android/.test(agent) ? 'Android' : /iPhone|iPad/.test(agent) ? 'iOS'
    : /Windows/.test(agent) ? 'Windows' : /Macintosh/.test(agent) ? 'macOS'
    : /Linux/.test(agent) ? 'Linux' : ''
  return [browser, os].filter(Boolean).join(' · ')
}

function category(value: unknown) {
  switch (value) {
    case 'administration':
    case 'configuration':
    case 'backup':
    case 'diagnostics':
    case 'repository':
    case 'protocol':
    case 'web':
      return value
    default:
      throw new Error('Invalid activity category')
  }
}

export function parseHoneypotHistory(value: unknown) {
  if (!value || typeof value !== 'object' || !('history' in value) || !Array.isArray(value.history) ||
      value.history.length > activityPageSize || !('hasMore' in value) || typeof value.hasMore !== 'boolean') {
    throw new Error('Invalid activity history')
  }
  const history = value.history.map((row: unknown) => {
    if (!row || typeof row !== 'object' || !('id' in row) || !('category' in row) || !('userAgent' in row) ||
        !(row.userAgent === null || typeof row.userAgent === 'string')) {
      throw new Error('Invalid activity record')
    }
    return { ...observation(row), id: count(row.id), category: category(row.category), userAgent: row.userAgent }
  })
  return { history, hasMore: value.hasMore }
}

export function parseHoneypotActivity(value: unknown) {
  if (!value || typeof value !== 'object' || !('recent' in value) || !Array.isArray(value.recent) ||
      !('activeMinutes' in value) || !('estimatedHits' in value) || !('updatedAt' in value) ||
      !('sources' in value) || !Array.isArray(value.sources) || value.sources.length > activityPageSize ||
      !('uniqueSources' in value) || !('identifiedAccounts' in value) || !('unattributedHits' in value) ||
      !('hasMore' in value) || typeof value.hasMore !== 'boolean') {
    throw new Error('Invalid honeypot activity')
  }
  const activeMinutes = count(value.activeMinutes)
  if (activeMinutes > 1440 || value.recent.length !== Math.min(activeMinutes, 50)) {
    throw new Error('Invalid activity window')
  }
  const recent = value.recent.map((row: unknown) => {
    if (!row || typeof row !== 'object' || !('lastHitAt' in row) || !('estimatedHits' in row)) {
      throw new Error('Invalid activity minute')
    }
    return { lastHitAt: timestamp(row.lastHitAt), estimatedHits: count(row.estimatedHits) }
  })
  return {
    sources: value.sources.map(source), hasMore: value.hasMore,
    uniqueSources: count(value.uniqueSources), identifiedAccounts: count(value.identifiedAccounts),
    unattributedHits: count(value.unattributedHits),
    recent, activeMinutes, estimatedHits: count(value.estimatedHits), updatedAt: timestamp(value.updatedAt),
  }
}
