import type { ControlJobStatus } from '../Api'

export type ResetReceipt = {
  id: string
  team: string | null
  challenge: string | null
  status: ControlJobStatus
  createdAtUtc: number
  finishedAtUtc: number | null
}

export type ResetPage = { jobs: ResetReceipt[]; hasMore: boolean }
const record = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object'
const timestamp = (value: unknown) =>
  typeof value === 'number' && Number.isSafeInteger(value) && value > 0 && value <= 8.64e15
const label = (value: unknown) => value === null || typeof value === 'string'
const isReceipt = (value: unknown): value is ResetReceipt => {
  if (!record(value) || typeof value.id !== 'string' || !/^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i.test(value.id))
    return false
  if (!timestamp(value.createdAtUtc) || !label(value.team) || !label(value.challenge)) return false
  switch (value.status) {
    case 'Queued':
    case 'Running':
      return value.finishedAtUtc === null
    case 'Succeeded':
    case 'Cancelled':
    case 'Failed':
      return timestamp(value.finishedAtUtc)
    default:
      return false
  }
}

export const parseResetPage = (value: unknown): ResetPage => {
  if (
    !record(value) ||
    typeof value.hasMore !== 'boolean' ||
    !Array.isArray(value.jobs) ||
    value.jobs.length > 50 ||
    !value.jobs.every(isReceipt)
  )
    throw new Error('Invalid reset history')
  return { jobs: value.jobs, hasMore: value.hasMore }
}
