import axios, { AxiosError, AxiosHeaders } from 'axios'
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { scrubFeedback } from './ErrorFeedback'
import { parseIssues, parseDetail } from './ErrorInbox'
import {
  safeBrowserReport,
  installErrorTelemetry,
  currentError,
  validErrorReference,
  resetErrorSession,
  safeStackFrames,
  subscribeErrors,
} from './ErrorTelemetry'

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
        headers: new AxiosHeaders({ 'x-rsctf-request-id': reference }),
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

test('API 5xx keeps only the server reference; expected errors and cancellations produce no incident', async () => {
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  client.defaults.adapter = async (config) => {
    throw new AxiosError('secret database path', 'ERR_BAD_RESPONSE', config, undefined, {
      data: { private: 'secret' },
      status: 500,
      statusText: 'Internal error',
      config,
      headers: new AxiosHeaders({ 'x-rsctf-request-id': reference }),
    })
  }
  await assert.rejects(
    client.get('/api/account/profile'),
    (error: unknown) => error instanceof Error && error.message.includes(reference) && !error.message.includes('secret')
  )
  assert.equal(currentError()?.reference, reference)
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
