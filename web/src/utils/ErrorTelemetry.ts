import axios, { type AxiosInstance, type AxiosError } from 'axios'

export type BrowserCode =
  'ReactFailure' | 'ScriptFailure' | 'UnhandledRejection' | 'NetworkFailure' | 'GatewayFailure' | 'UserReportedFailure'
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
export interface ErrorNotice {
  reference: string
  message: string
}
const REFERENCE = /^ERR-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/
let session: string | undefined
let client: AxiosInstance | undefined
let last: ErrorNotice | undefined
let minute = 0
let count = 0
const listeners = new Set<() => void>()
const references = new WeakMap<object, string>()

export const errorSession = (): string | undefined => {
  try {
    if (!session && typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function')
      session = crypto.randomUUID()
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
export const errorReference = (error: unknown): string | undefined =>
  typeof error === 'object' && error !== null ? references.get(error) : undefined

function publish(reference: string, error?: unknown): void {
  if (!validErrorReference(reference)) return
  if (typeof error === 'object' && error !== null) references.set(error, reference)
  last = { reference, message: `Something went wrong. Reference: ${reference}` }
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

export async function reportBrowserFailure(code: BrowserCode, error?: unknown): Promise<string | undefined> {
  if (!client || !errorSession() || typeof window === 'undefined') return undefined
  const known = errorReference(error)
  if (known) return known
  const now = Math.floor(Date.now() / 60_000)
  if (now !== minute) {
    minute = now
    count = 0
  }
  if (count++ >= 10) return undefined
  const generation = session
  try {
    const release = import.meta.env.VITE_APP_GIT_NAME?.replace(/^v/, '')
    const sha = import.meta.env.VITE_APP_GIT_SHA
    const report = {
      ...(/^\d{1,4}\.\d{1,4}\.\d{1,4}$/.test(release ?? '') ? { release } : {}),
      ...(/^[0-9a-f]{40}$/i.test(sha ?? '') ? { gitSha: sha } : {}),
      ...safeBrowserReport(code, window.location.pathname, navigator.userAgent),
      frames: safeStackFrames(error),
    }
    const result = await client.post<unknown>('/api/errors/report', report, { timeout: 3000 })
    const data = result.data
    if (
      generation !== session ||
      typeof data !== 'object' ||
      data === null ||
      !('accepted' in data) ||
      data.accepted !== true ||
      !('reference' in data) ||
      !validErrorReference(data.reference)
    )
      return undefined
    publish(data.reference, error)
    return data.reference
  } catch {
    return undefined
  }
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
      publish(reference, error)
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
    void reportBrowserFailure('ScriptFailure', event.error)
  }
  const onRejected = (event: PromiseRejectionEvent) => {
    if (axios.isCancel(event.reason) || axios.isAxiosError(event.reason)) return
    void reportBrowserFailure('UnhandledRejection', event.reason)
  }
  window.addEventListener('error', onError)
  window.addEventListener('unhandledrejection', onRejected)
  return () => {
    window.removeEventListener('error', onError)
    window.removeEventListener('unhandledrejection', onRejected)
  }
}
