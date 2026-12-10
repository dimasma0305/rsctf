import { HeadlessMantineProvider } from '@mantine/core'
import { Window } from 'happy-dom'
import i18next from 'i18next'
import assert from 'node:assert/strict'
import test from 'node:test'
import { act, createElement } from 'react'
import { I18nextProvider } from 'react-i18next'
import api from '../Api'
import { installTestDom } from '../test/installDom'
import { resetErrorSession } from '../utils/ErrorTelemetry'
import { ErrorFallback } from './ErrorFallback'

test('error recovery keeps actions reachable and reports only a safe reference', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games' })
  const restoreDom = installTestDom(browser)
  const i18n = i18next.createInstance()
  await i18n.init({ lng: 'en', resources: { en: { translation: { common: { button: { try_again: 'Try again' } } } } } })
  const { createRoot } = await import('react-dom/client')
  ;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  const container = browser.document.createElement('div')
  browser.document.body.append(container)
  const root = createRoot(container)
  let retries = 0
  const originalAdapter = api.instance.defaults.adapter
  const payloads: string[] = []
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  api.instance.defaults.adapter = async (config) => {
    payloads.push(String(config.data))
    return { data: { accepted: true, reference }, status: 202, statusText: 'Accepted', headers: {}, config }
  }
  try {
    await act(async () =>
      root.render(
        createElement(
          HeadlessMantineProvider,
          null,
          createElement(
            I18nextProvider,
            { i18n },
            createElement(ErrorFallback, {
              error: new Error('diagnostic fixture'),
              resetErrorBoundary: () => {
                retries++
              },
            })
          )
        )
      )
    )
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0))
    })
    assert.equal(browser.document.querySelector('details'), null)
    assert.equal(browser.document.querySelectorAll('h1').length, 1)
    assert.match(browser.document.querySelector('[role="alert"]')?.textContent ?? '', /Try again/)
    assert.equal(browser.document.querySelector('a')?.getAttribute('href'), '/games')
    const retry = Array.from(browser.document.querySelectorAll('button')).find(
      (button) => button.textContent === 'Try again'
    )
    await act(async () => retry?.click())
    assert.equal(retries, 1)
    assert.equal(browser.document.querySelector('textarea'), null)
    assert.ok(browser.document.body.textContent.includes(reference))
    assert.ok(browser.document.body.textContent.includes('This error was automatically reported'))
    assert.ok(!browser.document.body.textContent.includes('diagnostic fixture'))
    assert.ok(
      Array.from(browser.document.querySelectorAll('button')).some(
        (button) => button.textContent === 'Add more details'
      )
    )
    assert.equal(payloads.length, 1)
    assert.ok(!payloads[0].includes('diagnostic fixture'))
    const details = Array.from(browser.document.querySelectorAll('button')).find(
      (button) => button.textContent === 'Add more details'
    )
    await act(async () => details?.click())
    assert.ok(browser.document.querySelector('[role="dialog"] textarea'))
    assert.equal(payloads.length, 1, 'opening optional feedback does not resend the automatic report')
  } finally {
    api.instance.defaults.adapter = originalAdapter
    await act(async () => root.unmount())
    delete (globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
    await browser.happyDOM.close()
    restoreDom()
  }
})

test('a primitive React failure can retry a failed automatic report without exposing its value', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games' })
  const restoreDom = installTestDom(browser)
  const i18n = i18next.createInstance()
  await i18n.init({ lng: 'en' })
  const { createRoot } = await import('react-dom/client')
  ;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  const container = browser.document.createElement('div')
  browser.document.body.append(container)
  const root = createRoot(container)
  const originalAdapter = api.instance.defaults.adapter
  const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
  const payloads: string[] = []
  resetErrorSession()
  api.instance.defaults.adapter = async (config) => {
    payloads.push(String(config.data))
    if (payloads.length === 1) throw new Error('private diagnostic transport')
    return { data: { accepted: true, reference }, status: 202, statusText: 'Accepted', headers: {}, config }
  }
  try {
    await act(async () =>
      root.render(
        createElement(
          HeadlessMantineProvider,
          null,
          createElement(
            I18nextProvider,
            { i18n },
            createElement(ErrorFallback, { error: 'flag{private}', resetErrorBoundary: () => undefined })
          )
        )
      )
    )
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0))
    })
    assert.ok(browser.document.body.textContent.includes('Automatic reporting failed'))
    assert.ok(!browser.document.body.textContent.includes('flag{private}'))
    const retry = Array.from(browser.document.querySelectorAll('button')).find(
      (button) => button.textContent === 'Try reporting again'
    )
    await act(async () => retry?.click())
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0))
    })
    assert.ok(
      browser.document.body.textContent.includes(`This error was automatically reported. Reference: ${reference}`)
    )
    assert.equal(payloads.length, 2)
    assert.ok(payloads.every((body) => !body.includes('private')))
  } finally {
    api.instance.defaults.adapter = originalAdapter
    resetErrorSession()
    await act(async () => root.unmount())
    delete (globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
    await browser.happyDOM.close()
    restoreDom()
  }
})
