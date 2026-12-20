import type { ControlJobStatus } from '../Api'
import { record, timestamp, uuid, validJobFinish } from './AdHistoryValidation'

export type ResetReceipt = {
  id: string
  team: string | null
  challenge: string | null
  status: ControlJobStatus
  createdAtUtc: number
  finishedAtUtc: number | null
}

export type ResetPage = { jobs: ResetReceipt[]; hasMore: boolean }
const label = (value: unknown) => value === null || typeof value === 'string'
const isReceipt = (value: unknown): value is ResetReceipt => {
  if (!record(value) || !uuid(value.id)) return false
  if (!timestamp(value.createdAtUtc) || !label(value.team) || !label(value.challenge)) return false
  return validJobFinish(value.status, value.finishedAtUtc)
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
