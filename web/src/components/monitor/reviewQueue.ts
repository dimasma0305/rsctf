import type { ParticipationStatus, SuspicionEventResult, SuspicionRecordResult } from '@Api'

export const reviewBands = ['evidenced', 'investigate', 'watch', 'context', 'clean'] as const
export type ReviewBand = (typeof reviewBands)[number]
export type ReviewFilters = { band: ReviewBand | null; signal: string | null; status: ParticipationStatus | null }
export const initialFilters: ReviewFilters = { band: null, signal: null, status: null }

export interface IncidentTeam {
  participationId: number
  name: string
}

interface Query {
  freeText: string
  filters: { field: string; value: string }[]
}

export function signalLabel(type: string) {
  return type.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/([A-Z])([A-Z][a-z])/g, '$1 $2')
}

function matchesSignal(event: SuspicionEventResult, query: string) {
  const type = event.type ?? ''
  return type.toLowerCase().includes(query) || (query.includes(' ') && signalLabel(type).toLowerCase().includes(query))
}

export function matchesTeamIdentity(item: { teamName?: string; teamId?: number }, text: string) {
  if (/^#\d+$/.test(text)) return item.teamId != null && text === '#' + item.teamId
  return item.teamName?.toLowerCase().includes(text) ?? false
}

function matchesTeam(item: SuspicionRecordResult, query: Query, statusLabel?: string) {
  if (!query.freeText && !query.filters.length) return true
  const text = query.freeText.toLowerCase()
  if (text && !matchesTeamIdentity(item, text) && !item.events?.some((event) => matchesSignal(event, text)))
    return false

  return query.filters.every(({ field, value }) => {
    switch (field) {
      case 'team':
        return matchesTeamIdentity(item, value)
      case 'type':
        return item.events?.some((event) => matchesSignal(event, value))
      case 'band':
        return (item.band ?? 'clean').toLowerCase().includes(value)
      case 'score': {
        const min = value.match(/^>?(\d+)$/)
        return !!min && (item.score ?? 0) >= Number(min[1])
      }
      case 'status':
        return item.status?.toLowerCase().includes(value) || statusLabel?.toLowerCase().includes(value)
      default:
        return false
    }
  })
}

// Preserve the report's band ordering. Counts reflect other filters, so a reviewer
// can switch bands without losing their current search or participation filter.
export function reviewQueue(
  teams: SuspicionRecordResult[],
  query: Query,
  filters: ReviewFilters,
  statuses: ReadonlyMap<ParticipationStatus, { title: string }>
) {
  const counts = new Map<string, number>()
  const types = new Set<string>()
  const results: SuspicionRecordResult[] = []
  let total = 0
  for (const team of teams) {
    for (const event of team.events ?? []) if (event.type) types.add(event.type)
    if (filters.status && team.status !== filters.status) continue
    if (filters.signal && !team.events?.some((event) => event.type === filters.signal)) continue
    if (!matchesTeam(team, query, team.status && statuses.get(team.status)?.title)) continue
    const band = team.band ?? 'clean'
    counts.set(band, (counts.get(band) ?? 0) + 1)
    total++
    if (!filters.band || filters.band === band) results.push(team)
  }
  // A refresh may retire the selected signal. Keep the filter visible and clearable.
  if (filters.signal) types.add(filters.signal)
  const signals = [...types].sort().map((value) => ({ value, label: signalLabel(value) }))
  return { results, counts, total, signals }
}

export function latestSignal(team: SuspicionRecordResult, type: string | null) {
  let latest: SuspicionEventResult | undefined
  for (const event of team.events ?? []) {
    if (type && event.type !== type) continue
    if (!latest || (event.time ?? 0) > (latest.time ?? 0)) latest = event
  }
  return latest
}
