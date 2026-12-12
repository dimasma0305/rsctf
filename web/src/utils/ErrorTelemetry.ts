import axios, { type AxiosInstance, type AxiosError } from 'axios'
import { createUuid } from './Uuid'

export type BrowserCode = 'ReactFailure' | 'ScriptFailure' | 'UnhandledRejection' | 'NetworkFailure' | 'GatewayFailure'
export type BrowserRoute = 'Account' | 'Game' | 'Admin' | 'Challenge' | 'Team' | 'Other'
export interface BrowserReport {
  release?: string
  gitSha?: string
  frames?: { line: number; column: number }[]
  code: BrowserCode
  route: BrowserRoute
  browser: 'Chromium' | 'Firefox' | 'Safari' | 'Other'
  os: 'Windows' | 'Mac' | 'Linux' | 'Android' | 'Ios' | 'Other'
}
export type ErrorNotice =
  { state: 'reported'; reference: string } | { state: 'failed'; retry?: () => Promise<string | undefined> }
const REFERENCE = /^ERR-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/
let session: string | undefined
let client: AxiosInstance | undefined
let last: ErrorNotice | undefined
let minute = 0
let count = 0
const listeners = new Set<() => void>()
let references = new WeakMap<object, string>()
let reports = new WeakMap<object, Promise<string | undefined>>()
let attempts = new WeakMap<object, number>()
let handledRequests = new WeakSet<object>()
const MAX_ATTEMPTS = 3

export const errorSession = (): string | undefined => {
  try {
    if (!session && typeof crypto !== 'undefined') session = createUuid()
  } catch {
    // Diagnostic setup must never interrupt an application request.
  }
  return session
}
function notifyListeners(): void {
  for (const listener of listeners) {
    try {
      listener()
    } catch {
      // A diagnostic subscriber cannot replace the original request outcome.
    }
  }
}
export const resetErrorSession = (): void => {
  session = undefined
  last = undefined
  references = new WeakMap()
  reports = new WeakMap()
  attempts = new WeakMap()
  handledRequests = new WeakSet()
  notifyListeners()
}
export const subscribeErrors = (fn: () => void): (() => void) => {
  listeners.add(fn)
  return () => {
    listeners.delete(fn)
  }
}
export const currentError = (): ErrorNotice | undefined => last
export const validErrorReference = (value: unknown): value is string =>
  typeof value === 'string' && REFERENCE.test(value)
export function parseReportReceipt(data: unknown): string {
  if (
    typeof data !== 'object' ||
    data === null ||
    !('accepted' in data) ||
    data.accepted !== true ||
    !('reference' in data) ||
    !validErrorReference(data.reference)
  )
    throw new Error('Diagnostic receipt unavailable')
  return data.reference
}
export const errorReference = (error: unknown): string | undefined =>
  typeof error === 'object' && error !== null ? references.get(error) : undefined

function publish(reference: string, error?: unknown): void {
  if (!validErrorReference(reference)) return
  if (typeof error === 'object' && error !== null) references.set(error, reference)
  last = { state: 'reported', reference }
  notifyListeners()
}
function publishFailure(code: BrowserCode, error: unknown, key: object, attempt: number): void {
  if (code === 'ReactFailure') return
  last = {
    state: 'failed',
    retry: attempt < MAX_ATTEMPTS ? () => startReport(code, error, key) : undefined,
  }
  notifyListeners()
}

/** Project onto fixed enums before transmission. Never send error.message, stack or raw locations. */
export function safeBrowserReport(code: BrowserCode, pathname: string, agent: string): BrowserReport {
  const first = pathname.split('/')[1]
  const route: BrowserRoute =
    first === 'account'
      ? 'Account'
      : first === 'games'
        ? 'Game'
        : first === 'admin'
          ? 'Admin'
          : first === 'challenges'
            ? 'Challenge'
            : first === 'teams'
              ? 'Team'
              : 'Other'
  const browser = /Firefox\//.test(agent)
    ? 'Firefox'
    : /Chrome\/|Chromium\/|Edg\//.test(agent)
      ? 'Chromium'
      : /Safari\//.test(agent)
        ? 'Safari'
        : 'Other'
  const os = /Android/.test(agent)
    ? 'Android'
    : /iPhone|iPad/.test(agent)
      ? 'Ios'
      : /Windows/.test(agent)
        ? 'Windows'
        : /Macintosh/.test(agent)
          ? 'Mac'
          : /Linux/.test(agent)
            ? 'Linux'
            : 'Other'
  return { code, route, browser, os }
}

export function safeStackFrames(error: unknown): { line: number; column: number }[] {
  try {
    if (!(error instanceof Error) || typeof error.stack !== 'string') return []
    return error.stack
      .slice(0, 16_384)
      .split('\n')
      .slice(1, 17)
      .flatMap((line) => {
        // Only numeric locations survive. No function names, filenames or URLs leave the browser.
        const match = /:(\d{1,7}):(\d{1,7})\)?$/.exec(line)
        return match ? [{ line: Number(match[1]), column: Number(match[2]) }] : []
      })
      .slice(0, 8)
  } catch {
    return []
  }
}

function startReport(code: BrowserCode, error: unknown, key: object): Promise<string | undefined> {
  const attempt = (attempts.get(key) ?? 0) + 1
  if (attempt > MAX_ATTEMPTS) return Promise.resolve(undefined)
  attempts.set(key, attempt)
  const generation = errorSession()
  const now = Math.floor(Date.now() / 60_000)
  if (now !== minute) {
    minute = now
    count = 0
  }
  const report = async (): Promise<string | undefined> => {
    if (!client || !generation || typeof window === 'undefined' || count++ >= 10) {
      if (generation === session) publishFailure(code, error, key, attempt)
      return undefined
    }
    try {
      const release = import.meta.env.VITE_APP_GIT_NAME?.replace(/^v/, '')
      const sha = import.meta.env.VITE_APP_GIT_SHA
      const payload = {
        ...(/^\d{1,4}\.\d{1,4}\.\d{1,4}$/.test(release ?? '') ? { release } : {}),
        ...(/^[0-9a-f]{40}$/i.test(sha ?? '') ? { gitSha: sha } : {}),
        ...safeBrowserReport(code, window.location.pathname, navigator.userAgent),
        frames: safeStackFrames(error),
      }
      const result = await client.post<unknown>('/api/errors/report', payload, { timeout: 3000 })
      if (generation !== session) return undefined
      const reference = parseReportReceipt(result.data)
      if (code === 'ReactFailure') references.set(key, reference)
      else publish(reference, error)
      return reference
    } catch {
      if (generation === session) publishFailure(code, error, key, attempt)
      return undefined
    }
  }
  const pending = report()
  reports.set(key, pending)
  return pending
}

export function reportBrowserFailure(code: BrowserCode, error?: unknown): Promise<string | undefined> {
  const key = typeof error === 'object' && error !== null ? error : {}
  const known = references.get(key)
  if (known) return Promise.resolve(known)
  return reports.get(key) ?? startReport(code, error, key)
}

export function retryBrowserFailure(code: BrowserCode, error: object): Promise<string | undefined> {
  const known = references.get(error)
  return known ? Promise.resolve(known) : startReport(code, error, error)
}

export function installErrorTelemetry(instance: AxiosInstance): void {
  client = instance
  instance.interceptors.request.use((config) => {
    // Do not attach the ephemeral identifier to absolute or third-party URLs.
    if (config.url?.startsWith('/api/') && errorSession()) config.headers.set('x-rsctf-error-session', session)
    return config
  })
  instance.interceptors.response.use(undefined, (error: AxiosError) => {
    const path = error.config?.url
    if (path?.startsWith('/api/')) handledRequests.add(error)
    if (
      !path?.startsWith('/api/') ||
      path.startsWith('/api/errors/') ||
      path.startsWith('/api/admin/errors') ||
      axios.isCancel(error)
    )
      return Promise.reject(error)
    const status = error.response?.status
    if (status !== undefined && status < 500) return Promise.reject(error)
    // Ignore late results from a retired account/session.
    if (error.config?.headers.get('x-rsctf-error-session') !== session) return Promise.reject(error)
    const reference: unknown = error.response?.headers['x-rsctf-request-id']
    if (validErrorReference(reference)) {
      if (error.response?.headers['x-rsctf-error-reported'] === '1') publish(reference, error)
      else {
        attempts.set(error, 1)
        publishFailure('GatewayFailure', error, error, 1)
      }
      error.message = `Something went wrong. Reference: ${reference}`
    } else {
      error.message = 'The service could not be reached. Please try again.'
      void reportBrowserFailure(status ? 'GatewayFailure' : 'NetworkFailure', error)
    }
    return Promise.reject(error)
  })
}

export function installBrowserErrorListeners(): () => void {
  const onError = (event: ErrorEvent) => {
    void reportBrowserFailure('ScriptFailure', event.error ?? event)
  }
  const onRejected = (event: PromiseRejectionEvent) => {
    if (axios.isCancel(event.reason)) return
    if (axios.isAxiosError(event.reason)) {
      const status = event.reason.response?.status
      const path = event.reason.config?.url
      if (
        handledRequests.has(event.reason) ||
        path?.startsWith('/api/errors/') ||
        path?.startsWith('/api/admin/errors') ||
        (status !== undefined && status < 500)
      )
        return
    }
    void reportBrowserFailure(
      'UnhandledRejection',
      typeof event.reason === 'object' && event.reason !== null ? event.reason : (event.promise ?? event)
    )
  }
  window.addEventListener('error', onError)
  window.addEventListener('unhandledrejection', onRejected)
  return () => {
    window.removeEventListener('error', onError)
    window.removeEventListener('unhandledrejection', onRejected)
  }
}
