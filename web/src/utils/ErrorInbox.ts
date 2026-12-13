import type { AssetKind } from './BrowserAssets'

export type IssueStatus = 'New' | 'Recurring' | 'Resolved' | 'Ignored'
export interface ErrorIssue {
  id: string
  source: string
  code: string
  route: string
  location: string
  status: IssueStatus
  firstSeen: number
  lastSeen: number
  occurrences: number
  firstRelease: string
  lastRelease: string
  affectedSessions: number
}
export interface ErrorOccurrence {
  id: string
  seen: number
  release: string
  gitSha: string
  context: {
    requestId?: string
    operationId?: string
    jobId?: string
    workerId?: string
    bindingId?: number
    gameId?: number
    challengeId?: number
    lifecyclePhase?: 'Create' | 'Start' | 'NetworkAttach'
    assetKind?: AssetKind
    documentBeforeRelease?: boolean
    sameOrigin?: boolean
    hashedStaticAsset?: boolean
    extensionOrigin?: boolean
    documentRelease?: 'Previous' | 'Current' | 'Newer' | 'DifferentBuild' | 'Unknown'
    browser?: string
    os?: string
    frames?: { line: number; column: number }[]
  }
}
export interface ErrorFeedback {
  reference: string
  seen: number
  trying: string
  expected: string
  contactUser?: string
}
export interface ErrorDetail {
  occurrences: ErrorOccurrence[]
  feedback: ErrorFeedback[]
  trend: { hour: number; count: number }[]
}
export const ISSUE_STATUSES: IssueStatus[] = ['New', 'Recurring', 'Resolved', 'Ignored']
const object = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null && !Array.isArray(x)
const text = (x: unknown): x is string => typeof x === 'string' && x.length <= 2000
const number = (x: unknown): x is number => typeof x === 'number' && Number.isFinite(x)
export function parseIssues(value: unknown): ErrorIssue[] {
  if (
    !Array.isArray(value) ||
    value.length > 50 ||
    !value.every(
      (x: unknown) =>
        object(x) &&
        ['id', 'source', 'code', 'route', 'location', 'firstRelease', 'lastRelease'].every((key) => text(x[key])) &&
        ISSUE_STATUSES.includes(x.status as IssueStatus) &&
        ['firstSeen', 'lastSeen', 'occurrences', 'affectedSessions'].every((key) => number(x[key]))
    )
  )
    throw new Error('Invalid error inbox response')
  return value as ErrorIssue[]
}
export function parseDetail(value: unknown): ErrorDetail {
  const contextField = ([key, value]: [string, unknown]): boolean => {
    if (key === 'assetKind') return ['script', 'style', 'image', 'font', 'other'].includes(value as string)
    if (key === 'documentRelease')
      return ['Previous', 'Current', 'Newer', 'DifferentBuild', 'Unknown'].includes(value as string)
    if (['sameOrigin', 'hashedStaticAsset', 'extensionOrigin', 'documentBeforeRelease'].includes(key)) return typeof value === 'boolean'
    if (key === 'lifecyclePhase') return value === null || ['Create', 'Start', 'NetworkAttach'].includes(value as string)
    if (key === 'frames')
      return (
        Array.isArray(value) &&
        value.length <= 8 &&
        value.every((frame: unknown) => object(frame) && number(frame.line) && number(frame.column))
      )
    if (['gameId', 'challengeId', 'bindingId'].includes(key)) return value === null || number(value)
    return (
      ['requestId', 'operationId', 'jobId', 'workerId', 'browser', 'os'].includes(key) &&
      (value === null || text(value))
    )
  }
  if (
    !object(value) ||
    !Array.isArray(value.occurrences) ||
    value.occurrences.length > 50 ||
    !value.occurrences.every(
      (x: unknown) =>
        object(x) &&
        text(x.id) &&
        number(x.seen) &&
        text(x.release) &&
        text(x.gitSha) &&
        object(x.context) &&
        Object.entries(x.context).every(contextField)
    ) ||
    !Array.isArray(value.feedback) ||
    value.feedback.length > 50 ||
    !value.feedback.every(
      (x: unknown) =>
        object(x) &&
        text(x.reference) &&
        number(x.seen) &&
        text(x.trying) &&
        text(x.expected) &&
        (x.contactUser == null || text(x.contactUser))
    ) ||
    !Array.isArray(value.trend) ||
    value.trend.length > 24 ||
    !value.trend.every((x: unknown) => object(x) && number(x.hour) && number(x.count))
  )
    throw new Error('Invalid error detail response')
  return value as unknown as ErrorDetail
}
