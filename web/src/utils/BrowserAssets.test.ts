import axios from 'axios'
import { Window } from 'happy-dom'
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { installTestDom } from '../test/installDom'
import { classifyAsset, failedImport } from './BrowserAssets'
import { installErrorTelemetry, installBrowserErrorListeners, resetErrorSession } from './ErrorTelemetry'

test('resource metadata remains bounded when the URL is missing or unusable', () => {
  assert.deepEqual(classifyAsset('font').details, { assetKind: 'font' })
  assert.deepEqual(classifyAsset('image', 'x'.repeat(4097)).details, { assetKind: 'image' })
  assert.equal(failedImport(new Error('Network error')), undefined)
})

test('resource capture, Vite and rejection paths share one classified, sanitized receipt', async () => {
  const browser = new Window({ url: 'https://rsctf.test/admin/errors?token=secret' })
  const restore = installTestDom(browser)
  resetErrorSession()
  const client = axios.create()
  installErrorTelemetry(client)
  const payloads: string[] = []
  client.defaults.adapter = async (config) => {
    payloads.push(String(config.data))
    return { data: { accepted: true, reference: 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f' }, status: 202, statusText: 'Accepted', config, headers: {} }
  }
  const remove = installBrowserErrorListeners()
  try {
    await client.get('/api/test', { adapter: async (config) => ({
      data: {}, status: 200, statusText: 'OK', config, headers: { 'x-rsctf-frontend-age-ms': '0' },
    }) })
    const url = 'https://rsctf.test/static/abc12345.js?secret=private'
    const failure = new TypeError('Failed to fetch dynamically imported module: ' + url)
    const preload = new browser.Event('vite:preloadError')
    Object.defineProperty(preload, 'payload', { value: failure })
    browser.dispatchEvent(preload)
    const rejected = new browser.Event('unhandledrejection')
    Object.defineProperty(rejected, 'reason', { value: new TypeError(failure.message) })
    browser.dispatchEvent(rejected)
    browser.dispatchEvent(new browser.ErrorEvent('error', { error: failure }))
    browser.dispatchEvent(new browser.ErrorEvent('error', { filename: 'chrome-extension://private/code.js' }))
    await new Promise((resolve) => setTimeout(resolve, 0))
    const messages = payloads.map((body) => JSON.parse(body))
    assert.deepEqual(messages.map((m) => m.code), ['DynamicChunkFailure', 'RuntimeScriptFailure'])
    assert.equal(messages[0].hashedStaticAsset, true)
    assert.equal(messages[0].documentBeforeRelease, true)
    assert.equal(messages[0].sameOrigin, true)
    assert.equal(messages[0].route, 'Admin')
    assert.equal(messages[1].extensionOrigin, true)
    const css = new browser.Event('vite:preloadError')
    Object.defineProperty(css, 'payload', { value: new Error('Unable to preload CSS for /static/abc12345.css?private') })
    browser.dispatchEvent(css)
    await new Promise((resolve) => setTimeout(resolve, 0))
    assert.equal(JSON.parse(payloads[2]).assetKind, 'style')
    assert.equal(JSON.parse(payloads[2]).hashedStaticAsset, true)
    assert.ok(payloads.every((body) => !/abc12345|private|secret|test\/|extension:/.test(body)))
  } finally {
    remove()
    resetErrorSession()
    await browser.happyDOM.close()
    restore()
  }
})
