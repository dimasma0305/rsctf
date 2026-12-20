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
  bloodBonus: number
  teams: StandingChange[]
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

export function validPreview(value: unknown): value is BloodPreview {
  return record(value) && typeof value.previewId === 'string' &&
    /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i.test(value.previewId) &&
    Number.isSafeInteger(value.bloodBonus) && Array.isArray(value.teams) && value.teams.length <= 500 &&
    value.teams.every((team: unknown) => record(team) && typeof team.name === 'string' &&
      [team.teamId, team.points, team.newPoints, team.rank, team.newRank].every(Number.isSafeInteger) &&
      [team.overall, team.newOverall].every(Number.isFinite))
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
