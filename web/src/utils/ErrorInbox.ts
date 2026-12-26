import type { AssetKind } from './BrowserAssets'
import { isComponentName, isUiSource } from './UiTrace'

export type IssueStatus = 'New' | 'Recurring' | 'Resolved' | 'Ignored'
const methods = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS', 'OTHER'] as const
const causes = [
  'Database',
  'PoolTimeout',
  'DatabaseConnection',
  'DatabaseConflict',
  'QueryCancelled',
  'MissingRow',
  'DependencyTimeout',
  'DependencyConnection',
  'Internal',
  'Unavailable',
  'Runtime',
  'MissingImage',
  'StateConflict',
  'JobTimeout',
  'Rejected',
] as const
const jobKinds = [
  'ChallengeBuild',
  'BuildBatch',
  'VariantGeneration',
  'SecurityDerivation',
  'WorkloadRollout',
  'AdReconcile',
  'AdReset',
  'AdRollback',
  'AdActivate',
  'ImagePreflight',
  'CompetitionResume',
] as const
interface DiagnosticTrace {
  method?: (typeof methods)[number]
  httpStatus?: number
  elapsedMs?: number
  retryAfterSeconds?: number
  cause?: (typeof causes)[number]
  jobKind?: (typeof jobKinds)[number]
  serviceId?: number
  revision?: number
  site?: string
}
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
export interface TraceFrame {
  line: number
  column: number
  source?: { file: string; line: number; column: number; component?: string }
}
export interface ErrorOccurrence {
  id: string
  seen: number
  release: string
  gitSha: string
  trace?: DiagnosticTrace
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
    frames?: TraceFrame[]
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
const integer = (x: unknown, min: number, max: number) => number(x) && Number.isInteger(x) && x >= min && x <= max
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i
const siteId = /^[0-9a-f]{16}-\d{1,10}-\d{1,10}$/
const buildId = /^[0-9a-f]{40}$/
function validFrame(frame: unknown): frame is TraceFrame {
  if (
    !object(frame) ||
    !Object.keys(frame).every((key) => ['line', 'column', 'source'].includes(key)) ||
    !integer(frame.line, 0, 10_000_000) ||
    !integer(frame.column, 0, 10_000_000)
  ) return false
  const source = frame.source
  return source === undefined || (
    object(source) &&
    Object.keys(source).every((key) => ['file', 'line', 'column', 'component'].includes(key)) &&
    text(source.file) &&
    isUiSource(source.file) &&
    integer(source.line, 1, 10_000_000) &&
    integer(source.column, 1, 10_000_000) &&
    (source.component === undefined || (text(source.component) && isComponentName(source.component)))
  )
}

function validTrace(trace: unknown): trace is DiagnosticTrace {
  return (
    object(trace) &&
    Object.entries(trace).every(([key, field]) => {
      switch (key) {
        case 'method':
          return methods.some((method) => method === field)
        case 'httpStatus':
          return integer(field, 500, 599)
        case 'elapsedMs':
          return integer(field, 0, 4_294_967_295)
        case 'retryAfterSeconds':
          return integer(field, 0, 86_400)
        case 'cause':
          return causes.some((cause) => cause === field)
        case 'jobKind':
          return jobKinds.some((job) => job === field)
        case 'serviceId':
        case 'revision':
          return integer(field, 0, 2_147_483_647)
        case 'site':
          return text(field) && siteId.test(field)
        default:
          return false
      }
    })
  )
}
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
export function parseDetail(value: unknown, reference?: string): ErrorDetail {
  const contextField = ([key, value]: [string, unknown]): boolean => {
    if (key === 'assetKind') return ['script', 'style', 'image', 'font', 'other'].includes(value as string)
    if (key === 'documentRelease')
      return ['Previous', 'Current', 'Newer', 'DifferentBuild', 'Unknown'].includes(value as string)
    if (['sameOrigin', 'hashedStaticAsset', 'extensionOrigin', 'documentBeforeRelease'].includes(key))
      return typeof value === 'boolean'
    if (key === 'lifecyclePhase')
      return value === null || ['Create', 'Start', 'NetworkAttach'].includes(value as string)
    if (key === 'frames') return Array.isArray(value) && value.length <= 8 && value.every(validFrame)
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
        integer(x.seen, 0, 8_640_000_000_000_000) &&
        text(x.release) &&
        text(x.gitSha) &&
        (x.trace == null || validTrace(x.trace)) &&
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
  const detail = value as unknown as ErrorDetail
  if (!reference) return detail
  // A previous server version can ignore the reference query during a rollout.
  const match = detail.occurrences.find((entry) => entry.id === reference)
  if (!match) throw new Error('Requested occurrence is no longer available')
  return { ...detail, occurrences: [match], feedback: detail.feedback.filter((row) => row.reference === reference) }
}

export function resolveSiteCommand({ gitSha, trace }: ErrorOccurrence): string | undefined {
  if (trace?.site && siteId.test(trace.site) && buildId.test(gitSha)) {
    return `python3 scripts/resolve-error-site.py ${gitSha} ${trace.site}`
  }
}

/** Export individual approved fields only. Never include feedback, locations or session data. */
export function diagnosticText(issue: Pick<ErrorIssue, 'source' | 'code'>, entry: ErrorOccurrence): string {
  const { context, trace } = entry
  const lines: string[] = []
  if (uuid.test(entry.id)) lines.push(`ERR-${entry.id}`)
  if (/^[A-Za-z0-9]{1,24}$/.test(issue.source) && /^[A-Za-z0-9]{1,64}$/.test(issue.code)) {
    lines.push(`${issue.source} / ${issue.code}`)
  }
  if (integer(entry.seen, 0, 8_640_000_000_000_000)) lines.push(new Date(entry.seen).toISOString())
  if (/^\d+\.\d+\.\d+$/.test(entry.release)) lines.push(`Release v${entry.release}`)
  if (buildId.test(entry.gitSha)) lines.push(`Build ${entry.gitSha}`)
  if (trace && validTrace(trace)) {
    for (const [key, value] of Object.entries(trace)) lines.push(`${key} ${value}`)
  }
  for (const key of ['requestId', 'operationId', 'jobId', 'workerId'] as const) {
    const id = context[key]
    if (id && uuid.test(id)) lines.push(`${key} ${key === 'requestId' ? 'ERR-' : ''}${id}`)
  }
  for (const key of ['gameId', 'challengeId', 'bindingId'] as const) {
    if (integer(context[key], 1, 2_147_483_647)) lines.push(`${key} ${context[key]}`)
  }
  if (context.lifecyclePhase) lines.push(`Phase ${context.lifecyclePhase}`)
  if (context.documentRelease) lines.push(`Document ${context.documentRelease}`)
  if (context.assetKind) lines.push(`Asset ${context.assetKind}`)
  if (context.browser && ['Chromium', 'Firefox', 'Safari', 'Other'].includes(context.browser)) {
    lines.push(`Browser ${context.browser}`)
  }
  if (context.os && ['Windows', 'Mac', 'Linux', 'Android', 'Ios', 'Other'].includes(context.os)) {
    lines.push(`OS ${context.os}`)
  }
  for (const key of ['sameOrigin', 'hashedStaticAsset', 'extensionOrigin', 'documentBeforeRelease'] as const) {
    if (typeof context[key] === 'boolean') lines.push(`${key} ${context[key]}`)
  }
  for (const { line, column } of context.frames ?? []) lines.push(`Frame ${line}:${column}`)
  return lines.join('\n')
}
