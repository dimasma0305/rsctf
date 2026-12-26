import axios, { type AxiosInstance, type AxiosError } from 'axios'
import { classifyAsset, failedImport, resourceFailure, type AssetDetails, type BrowserAsset } from './BrowserAssets'
import { uiAssetId, type BrowserFrame } from './UiTrace'
import { createUuid } from './Uuid'

export type BrowserCode = 'ReactFailure' | 'ScriptFailure' | 'RuntimeScriptFailure' | 'DynamicChunkFailure' | 'AssetLoadFailure' | 'UnhandledRejection' | 'NetworkFailure' | 'GatewayFailure'
export type BrowserRoute = 'Account' | 'Game' | 'Admin' | 'Challenge' | 'Team' | 'Other'
export interface BrowserReport extends Partial<AssetDetails> {
  documentBeforeRelease?: boolean
  release?: string
  gitSha?: string
  frames?: BrowserFrame[]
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
let documentBeforeRelease: boolean | undefined
const listeners = new Set<() => void>()
let references = new WeakMap<object, string>()
let reports = new WeakMap<object, Promise<string | undefined>>()
let attempts = new WeakMap<object, number>()
let handledRequests = new WeakSet<object>()
const MAX_ATTEMPTS = 3
const recentAssets = new Map<string, { at: number; key: object }>()
let metadata = new WeakMap<object, AssetDetails & Pick<BrowserReport, 'frames'>>()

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
  recentAssets.clear()
  documentBeforeRelease = undefined
  metadata = new WeakMap()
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

function browserFrame(line: number, column: number, raw?: string): BrowserFrame {
  const frame: BrowserFrame = { line, column }
  if (!raw || raw.length > 4096 || !column) return frame
  try {
    const url = new URL(raw)
    if (
      (url.protocol === 'https:' || url.protocol === 'http:') &&
      url.origin === window.location.origin &&
      !url.username &&
      !url.password
    ) {
      const id = uiAssetId(url.pathname)
      if (id) frame.assetId = id
    }
  } catch {
    // Script coordinates are still useful without an identifiable asset.
  }
  return frame
}

export function safeStackFrames(error: unknown): BrowserFrame[] {
  try {
    if (!(error instanceof Error) || typeof error.stack !== 'string') return []
    const lines = error.stack.slice(0, 16_384).split('\n')
    // Firefox and Safari can start directly with a frame. Skip Chromium's
    // message line. Never serialize the original stack, URL or function name.
    const start = /^[^\s@]*@https?:\/\//.test(lines[0]) ? 0 : 1
    return lines
      .slice(start, start + 16)
      .flatMap((line) => {
        const match = /:(\d{1,7}):(\d{1,7})\)?$/.exec(line)
        if (!match) return []
        const prefix = line.slice(0, match.index).trimStart()
        const url = /^(?:at (?:async )?(?:[^()]*\()?|[^@]*@)(https?:\/\/[^\s]+)$/.exec(prefix)?.[1]
        return [browserFrame(Number(match[1]), Number(match[2]), url)]
      })
      .slice(0, 8)
  } catch {
    return []
  }
}

/** Script errors may have coordinates even when the browser withholds the stack. */
export function scriptFrames(error: unknown, line: number, column: number, filename?: string) {
  const frames = safeStackFrames(error)
  if (frames.length) return frames
  if (!Number.isInteger(line) || line < 1 || line > 10_000_000) return []
  if (!Number.isInteger(column) || column < 0 || column > 10_000_000) return []
  return [browserFrame(line, column, filename)]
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
      const details = metadata.get(key)
      const payload = {
        ...(/^\d{1,4}\.\d{1,4}\.\d{1,4}$/.test(release ?? '') ? { release } : {}),
        ...(/^[0-9a-f]{40}$/i.test(sha ?? '') ? { gitSha: sha } : {}),
        ...safeBrowserReport(code, window.location.pathname, navigator.userAgent),
        documentBeforeRelease,
        ...details,
        frames: details?.frames ?? safeStackFrames(error),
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
  instance.interceptors.response.use((response) => {
    const age = response.headers['x-rsctf-frontend-age-ms']
    if (response.config.url?.startsWith('/api/') && typeof age === 'string' && /^\d{1,15}$/.test(age)) {
      // Compare elapsed clocks only. Nothing about the user's clock or
      // navigation timestamp is included in a report.
      documentBeforeRelease = performance.now() > Number(age)
    }
    return response
  }, (error: AxiosError) => {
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

/** Browsers raise this when an observer callback resizes something; it is delivered next frame, nothing failed. */
const RESIZE_OBSERVER_NOTICE = /^ResizeObserver loop (?:completed with undelivered notifications|limit exceeded)/

export function installBrowserErrorListeners(): () => void {
  const assetFailure = (asset: BrowserAsset, value: unknown) => {
    const key = typeof value === 'object' && value !== null ? value : {}
    if (reports.has(key)) return
    const now = performance.now()
    if (asset.identity) {
      for (const [id, entry] of recentAssets) {
        if (now - entry.at > 3000) recentAssets.delete(id)
      }
      const previous = recentAssets.get(asset.identity)
      const pending = previous && reports.get(previous.key)
      if (pending) {
        reports.set(key, pending)
        return
      }
      if (recentAssets.size < 32) {
        const id = asset.identity
        recentAssets.set(id, { key, at: now })
        // Release the local correlation key even if this is the last
        // failed resource in a long-lived tab.
        window.setTimeout(() => {
          if (recentAssets.get(id)?.at === now) recentAssets.delete(id)
        }, 3000)
      }
    }
    metadata.set(key, asset.details)
    void reportBrowserFailure(asset.dynamic ? 'DynamicChunkFailure' : 'AssetLoadFailure', key)
  }
  const onError = (event: ErrorEvent) => {
    if (event.target !== window) {
      const asset = resourceFailure(event.target)
      if (asset) assetFailure(asset, event)
      return
    }
    const error: unknown = event.error
    if (!error && RESIZE_OBSERVER_NOTICE.test(event.message)) return
    const key = typeof error === 'object' && error !== null ? error : event
    const asset = failedImport(error)
    if (asset) return assetFailure(asset, key)
    metadata.set(key, {
      ...classifyAsset('script', event.filename).details,
      frames: scriptFrames(error, event.lineno, event.colno, event.filename),
    })
    void reportBrowserFailure('RuntimeScriptFailure', key)
  }
  const onFont = (event: Event) => assetFailure(classifyAsset('font'), event)
  // Reporting only. Automatic navigation would destroy unsaved editor state.
  const onPreload = (event: Event) => {
    const error = 'payload' in event ? event.payload : event
    if (axios.isAxiosError(error) || axios.isCancel(error)) return
    const asset = failedImport(error, true)
    if (asset) assetFailure(asset, error)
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
    const asset = failedImport(event.reason)
    if (asset) return assetFailure(asset, event.reason)
    void reportBrowserFailure(
      'UnhandledRejection',
      typeof event.reason === 'object' && event.reason !== null ? event.reason : (event.promise ?? event)
    )
  }
  window.addEventListener('error', onError, true)
  window.addEventListener('vite:preloadError', onPreload)
  document.fonts?.addEventListener('loadingerror', onFont)
  window.addEventListener('unhandledrejection', onRejected)
  return () => {
    window.removeEventListener('error', onError, true)
    window.removeEventListener('vite:preloadError', onPreload)
    document.fonts?.removeEventListener('loadingerror', onFont)
    recentAssets.clear()
    window.removeEventListener('unhandledrejection', onRejected)
  }
}
