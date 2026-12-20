import api from '@Api'
import { assertJsonResponse } from './ChallengePolling'

// Both steps use the same one-request-per-ten-seconds organizer bucket.
export function bonusWait(lastResponse: number | null, now: number): number {
  return lastResponse === null ? 0 : Math.max(0, Math.ceil((lastResponse + 10_000 - now) / 1000))
}

interface StandingChange {
  teamId: number
  name: string
  points: number
  newPoints: number
  overall: number
  newOverall: number
  rank: number
  newRank: number
}

export interface BloodPreview {
  previewId: string
  expiresAt: number
  bloodBonus: number
  teams: StandingChange[]
}

export function bonusExpired(preview: BloodPreview, now: number): boolean {
  return now >= preview.expiresAt
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function nonnegative(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
}

function validStanding(team: unknown): team is StandingChange {
  return record(team) && typeof team.name === 'string' &&
    nonnegative(team.teamId) && team.teamId > 0 &&
    nonnegative(team.points) && nonnegative(team.newPoints) && team.newPoints <= team.points &&
    nonnegative(team.rank) && nonnegative(team.newRank) &&
    [team.overall, team.newOverall].every(score =>
      typeof score === 'number' && Number.isFinite(score) && score >= 0 && score <= 100)
}

export function validPreview(value: unknown): value is BloodPreview {
  if (!record(value) || typeof value.previewId !== 'string' ||
      !/^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(value.previewId) ||
      !nonnegative(value.expiresAt) || value.expiresAt === 0 ||
      !nonnegative(value.bloodBonus) || !value.bloodBonus || value.bloodBonus >= 2 ** 30 ||
      !Array.isArray(value.teams) || value.teams.length > 500) return false
  const seen = new Set<number>()
  for (const team of value.teams) {
    if (!validStanding(team) || seen.has(team.teamId) ||
        team.rank > value.teams.length || team.newRank > value.teams.length) return false
    seen.add(team.teamId)
  }
  return true
}

export async function previewRemoval(gameId: number) {
  const data = assertJsonResponse(await api.instance.post<unknown>(`/api/edit/games/${gameId}/blood-bonus/preview`))
  if (!validPreview(data)) throw new Error('Invalid scoreboard preview')
  return data
}

export async function confirmRemoval(gameId: number, previewId: string) {
  const data = assertJsonResponse(await api.instance.post<unknown>(`/api/edit/games/${gameId}/blood-bonus/remove`, { previewId }))
  if (!record(data) || data.bloodBonus !== 0) throw new Error('Invalid bonus confirmation')
}
