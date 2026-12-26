import axios, { AxiosError, AxiosHeaders } from 'axios'
import { Window } from 'happy-dom'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { test } from 'node:test'
import { installTestDom } from '../test/installDom'
import { scrubFeedback } from './ErrorFeedback'
import { parseIssues, parseDetail } from './ErrorInbox'
import {
  safeBrowserReport,
  installErrorTelemetry,
  currentError,
  validErrorReference,
  parseReportReceipt,
  resetErrorSession,
  safeStackFrames,
  scriptFrames,
  subscribeErrors,
  reportBrowserFailure,
  installBrowserErrorListeners,
} from './ErrorTelemetry'

test('manual and automatic reports require a confirmed, well-formed receipt', () => {
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  assert.equal(parseReportReceipt({ accepted: true, reference }), reference)
  for (const bad of [null, { accepted: false, reference }, { accepted: true, reference: 'bad' }, { reference }]) {
    assert.throws(() => parseReportReceipt(bad))
  }
})

test('diagnostic setup and subscribers cannot interrupt API requests', async () => {
  resetErrorSession()
  const cryptoDescriptor = Object.getOwnPropertyDescriptor(globalThis, 'crypto')
  Object.defineProperty(globalThis, 'crypto', {
    configurable: true,
    value: {
      randomUUID: () => {
        throw new Error('diagnostic unavailable')
      },
    },
  })
  try {
    const client = axios.create()
    installErrorTelemetry(client)
    client.defaults.adapter = async (config) => {
      assert.equal(config.headers.get('x-rsctf-error-session'), undefined)
      return { data: 'ok', status: 200, statusText: 'OK', config, headers: {} }
    }
    assert.equal((await client.get('/api/account/profile')).data, 'ok')
  } finally {
    if (cryptoDescriptor) Object.defineProperty(globalThis, 'crypto', cryptoDescriptor)
    else Reflect.deleteProperty(globalThis, 'crypto')
  }

  const unsubscribe = subscribeErrors(() => {
    throw new Error('subscriber failed')
  })
  try {
    const client = axios.create()
    installErrorTelemetry(client)
    const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
    client.defaults.adapter = async (config) => {
      throw new AxiosError('private failure', 'ERR_BAD_RESPONSE', config, undefined, {
        data: {},
        status: 500,
        statusText: 'Internal error',
        config,
        headers: new AxiosHeaders({ 'x-rsctf-request-id': reference, 'x-rsctf-error-reported': '1' }),
      })
    }
    await assert.rejects(
      client.get('/api/account/profile'),
      (error: unknown) => error instanceof Error && error.message.includes(reference)
    )
    assert.doesNotThrow(() => resetErrorSession())
  } finally {
    unsubscribe()
  }
})

test('automatic report projects secrets onto fixed enums before transmission', () => {
  const report = safeBrowserReport(
    'ReactFailure',
    '/games/flag{secret}?token=password#private',
    'Mozilla Firefox/100 Linux confidential'
  )
  assert.deepEqual(report, { code: 'ReactFailure', route: 'Game', browser: 'Firefox', os: 'Linux' })
  assert.equal(JSON.stringify(report).includes('secret'), false)
  assert.equal(validErrorReference('ERR-private-token'), false)
})

test('voluntary feedback removes recognizable private tokens before transmission', () => {
  assert.equal(
    scrubFeedback('open page flag{secret} password=private https://private.invalid me@example.invalid'),
    'open page [redacted] [redacted] [redacted] [redacted]'
  )
})

test('stack projection discards names, URLs and messages, and bounds frames', () => {
  const error = new Error('flag{private}')
  error.stack = 'Error: flag{private}\n' + 'at privateFunction (https://private.invalid/token:123:45)\n'.repeat(20)
  assert.deepEqual(
    safeStackFrames(error),
    Array.from({ length: 8 }, () => ({ line: 123, column: 45 }))
  )
  Object.defineProperty(error, 'stack', {
    get() {
      throw new Error('private getter')
    },
  })
  assert.deepEqual(safeStackFrames(error), [])
})

test('browser frames identify only first-party release assets and never send raw source details', () => {
  const browser = new Window({ url: 'https://rsctf.test/games/secret' })
  const restore = installTestDom(browser)
  try {
    const path = '/static/index.79eca180086bb030.i72mmxs8.js'
    const url = 'https://rsctf.test' + path + '?secret=password#flag'
    const frame = { line: 11, column: 29, assetId: createHash('sha256').update(path).digest('hex').slice(0, 32) }
    const error = new Error('flag{secret}')
    for (const stack of [
      `PrivateView@${url}:11:29`,
      `Error: secret\n    at PrivateView (${url}:11:29)`,
      `Error: secret\n    at async ${url}:11:29`,
    ]) {
      error.stack = stack
      assert.deepEqual(safeStackFrames(error), [frame])
    }
    assert.deepEqual(scriptFrames(null, 11, 29, url), [frame])
    for (const foreign of [
      'https://foreign.test' + path,
      'https://user:secret@rsctf.test' + path,
      'https://rsctf.test/secret.tsx',
      'chrome-extension://private' + path,
    ]) {
      assert.deepEqual(scriptFrames(null, 11, 29, foreign), [{ line: 11, column: 29 }])
    }
  } finally {
    restore()
  }
})

test('script coordinates survive a missing stack without raw location or duplicate frames', () => {
  assert.deepEqual(scriptFrames(null, 14, 7), [{ line: 14, column: 7 }])
  assert.deepEqual(scriptFrames(null, 0, 7), [])
  assert.deepEqual(scriptFrames(null, 14, 10_000_001), [])
  assert.deepEqual(scriptFrames(null, -1, 0), [])
  const script = new Error('private')
  script.stack = 'Error: private\n at sensitive (https://private.invalid/example.js:18:42)'
  assert.deepEqual(scriptFrames(script, 14, 7), [{ line: 18, column: 42 }])
})

test('API 5xx keeps only the server reference; expected errors and cancellations produce no incident', async () => {
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  let browserReports = 0
  client.defaults.adapter = async (config) => {
    if (config.url === '/api/errors/report') browserReports++
    throw new AxiosError('secret database path', 'ERR_BAD_RESPONSE', config, undefined, {
      data: { private: 'secret' },
      status: 500,
      statusText: 'Internal error',
      config,
      headers: new AxiosHeaders({ 'x-rsctf-request-id': reference, 'x-rsctf-error-reported': '1' }),
    })
  }
  await assert.rejects(
    client.get('/api/account/profile'),
    (error: unknown) => error instanceof Error && error.message.includes(reference) && !error.message.includes('secret')
  )
  assert.deepEqual(currentError(), { state: 'reported', reference })
  assert.equal(browserReports, 0)
  resetErrorSession()
  for (const status of [400, 401, 403, 404, 409, 429]) {
    client.defaults.adapter = async (config) => {
      throw new AxiosError('expected', undefined, config, undefined, {
        data: {},
        status,
        statusText: '',
        config,
        headers: {},
      })
    }
    await assert.rejects(client.get('/api/game/1'))
    assert.equal(currentError(), undefined)
  }
  client.defaults.adapter = async () => {
    throw new axios.CanceledError()
  }
  await assert.rejects(client.get('/api/game/1'))
  assert.equal(currentError(), undefined)
  assert.equal(browserReports, 0)
})

test('admin parsers reject malformed or unbounded responses before rendering', () => {
  assert.throws(() => parseIssues({ status: 'New' }))
  assert.throws(() => parseIssues(Array.from({ length: 51 }, () => ({}))))
  assert.throws(() => parseDetail({ occurrences: [{ context: { body: 'secret' } }], feedback: [], trend: [] }))
  assert.deepEqual(parseDetail({ occurrences: [], feedback: [], trend: [] }), {
    occurrences: [],
    feedback: [],
    trend: [],
  })
})

test('script and rejection listeners automatically report each failure once without private details', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games/flag{private}?token=secret' })
  const restore = installTestDom(browser)
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  const payloads: string[] = []
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  client.defaults.adapter = async (config) => {
    payloads.push(String(config.data))
    return { data: { accepted: true, reference }, status: 202, statusText: 'Accepted', config, headers: {} }
  }
  const remove = installBrowserErrorListeners()
  try {
    const script = new Error('flag{private} https://private.invalid/source.ts')
    script.stack = 'Error: flag{private}\n at privateFunction (https://private.invalid/source.ts:12:3)'
    browser.dispatchEvent(new browser.ErrorEvent('error', { error: script }))
    browser.dispatchEvent(new browser.ErrorEvent('error', { error: script }))
    // Harmless browser layout notices are not failures.
    for (const message of [
      'ResizeObserver loop completed with undelivered notifications.',
      'ResizeObserver loop limit exceeded',
    ])
      browser.dispatchEvent(new browser.ErrorEvent('error', { message }))
    const rejection = new Error('password=secret')
    const rejected = (reason: unknown) => {
      const event = new browser.Event('unhandledrejection')
      Object.defineProperty(event, 'reason', { value: reason })
      return event
    }
    browser.dispatchEvent(rejected(rejection))
    browser.dispatchEvent(rejected(rejection))
    const external = new AxiosError('private external request', 'ERR_NETWORK')
    browser.dispatchEvent(rejected(external))
    browser.dispatchEvent(rejected(external))
    const expected = new AxiosError('expected client response')
    expected.response = { status: 404 } as AxiosError['response']
    browser.dispatchEvent(rejected(expected))
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(payloads.length, 3)
    assert.deepEqual(
      payloads.map((body) => JSON.parse(body).code),
      ['RuntimeScriptFailure', 'UnhandledRejection', 'UnhandledRejection']
    )
    for (const body of payloads) {
      assert.ok(!/private|secret|source\.ts|privateFunction|flag\{/.test(body))
      assert.deepEqual(
        Object.keys(JSON.parse(body)).filter(
          (key) => !['code', 'route', 'browser', 'os', 'frames', 'release', 'gitSha', 'assetKind', 'sameOrigin', 'hashedStaticAsset', 'extensionOrigin', 'documentBeforeRelease'].includes(key)
        ),
        []
      )
    }
  } finally {
    remove()
    resetErrorSession()
    await browser.happyDOM.close()
    restore()
  }
})

test('failed diagnostic requests never recurse and manual retry is bounded', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games' })
  const restore = installTestDom(browser)
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  let requests = 0
  client.defaults.adapter = async (config) => {
    requests++
    throw new AxiosError('private diagnostic transport', 'ERR_NETWORK', config)
  }
  try {
    const error = new Error('private browser failure')
    assert.equal(await reportBrowserFailure('ScriptFailure', error), undefined)
    assert.equal(currentError()?.state, 'failed')
    for (let attempt = 0; attempt < 2; attempt++) {
      const notice = currentError()
      if (notice?.state !== 'failed') throw new Error('Expected retry notice')
      await notice.retry?.()
    }
    assert.equal(requests, 3)
    const notice = currentError()
    if (notice?.state !== 'failed') throw new Error('Expected failed notice')
    assert.equal(notice.retry, undefined)
    assert.equal(await reportBrowserFailure('ScriptFailure', error), undefined)
    assert.equal(requests, 3)
  } finally {
    resetErrorSession()
    await browser.happyDOM.close()
    restore()
  }
})

test('network and gateway failures automatically report once; a server reference never duplicates', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games' })
  const restore = installTestDom(browser)
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  const remove = installBrowserErrorListeners()
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  const reports: string[] = []
  client.defaults.adapter = async (config) => {
    if (config.url === '/api/errors/report') {
      reports.push(String(config.data))
      return { data: { accepted: true, reference }, status: 202, statusText: 'Accepted', config, headers: {} }
    }
    if (config.url === '/api/network') throw new AxiosError('private network detail', 'ERR_NETWORK', config)
    if (config.url === '/api/gateway')
      throw new AxiosError('private gateway detail', 'ERR_BAD_RESPONSE', config, undefined, {
        data: { private: 'flag{secret}' },
        status: 502,
        statusText: 'Bad Gateway',
        config,
        headers: {},
      })
    throw new AxiosError('private server detail', 'ERR_BAD_RESPONSE', config, undefined, {
      data: {},
      status: 500,
      statusText: 'Internal error',
      config,
      headers: new AxiosHeaders({ 'x-rsctf-request-id': reference }),
    })
  }
  try {
    await assert.rejects(client.get('/api/network'))
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(reports.length, 1)
    assert.equal(JSON.parse(reports[0]).code, 'NetworkFailure')
    await assert.rejects(client.get('/api/gateway'))
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(reports.length, 2)
    assert.equal(JSON.parse(reports[1]).code, 'GatewayFailure')
    const serverError = await client.get('/api/server').then(
      () => undefined,
      (error: unknown) => error
    )
    const rejection = new browser.Event('unhandledrejection')
    Object.defineProperty(rejection, 'reason', { value: serverError })
    browser.dispatchEvent(rejection)
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(reports.length, 2)
    assert.equal(currentError()?.state, 'failed')
    assert.ok(reports.every((body) => !/private|secret|flag\{/.test(body)))
  } finally {
    remove()
    resetErrorSession()
    await browser.happyDOM.close()
    restore()
  }
})
