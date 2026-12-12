import { HeadlessMantineProvider } from '@mantine/core'
import { mdiServer } from '@mdi/js'
import i18next from 'i18next'
import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement, ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { I18nextProvider } from 'react-i18next'
import interfaceEn from '../../locales/en-US/interface.json'
import { RequestError } from '../RequestError'
import { LoadingState } from './LoadingState'
import { Metric } from './Metric'
import { SearchInput } from './SearchInput'
import { SectionCard } from './SectionCard'
import { STATUS_ICON_SIZE, STATUS_TONES, StatusAlert } from './StatusAlert'

const i18n = i18next.createInstance()
await i18n.init({ lng: 'en', fallbackLng: 'en', resources: { en: { translation: { interface: interfaceEn } } } })

const render = (node: ReactNode) =>
  renderToStaticMarkup(createElement(HeadlessMantineProvider, null, createElement(I18nextProvider, { i18n }, node)))

test('status alerts map each tone to one role and a hidden, fixed-size icon', () => {
  for (const tone of Object.keys(STATUS_TONES) as (keyof typeof STATUS_TONES)[]) {
    const html = render(createElement(StatusAlert, { tone, title: 'Heading' }, 'Body'))
    assert.match(html, new RegExp(`role="${STATUS_TONES[tone].role}"`), tone)
    assert.match(html, new RegExp(`data-tone="${tone}"`), tone)
    assert.match(html, /aria-hidden="true"/, `${tone} icon is decorative`)
  }
  assert.equal(STATUS_TONES.error.role, 'alert')
  assert.equal(STATUS_TONES.info.role, 'status')
  assert.equal(STATUS_TONES.neutral.color, 'gray')
  assert.equal(STATUS_ICON_SIZE, 0.9)
})

test('status alerts can drop the icon and override the live role', () => {
  const html = render(createElement(StatusAlert, { tone: 'warning', hideIcon: true, role: 'note' }, 'Heads up'))
  assert.match(html, /role="note"/)
  assert.doesNotMatch(html, /<svg/)
})

test('dismissible alerts name the close button and respect the caller’s label', () => {
  for (const closeButtonLabel of [undefined, 'Dismiss reminder']) {
    const html = render(
      createElement(StatusAlert, { tone: 'info', withCloseButton: true, closeButtonLabel }, 'Reminder')
    )
    assert.match(html, new RegExp(`<button[^>]*aria-label="${closeButtonLabel ?? 'Close'}"`))
  }
})

test('failed reads keep one retry action, announce pending retries and distinguish stale data', () => {
  const props = { name: 'events', onRetry: async () => undefined }
  const initial = render(createElement(RequestError, props))
  assert.match(initial, /role="alert"/)
  assert.match(initial, /Could not load events/)
  assert.ok(initial.includes(interfaceEn.request.hint))
  assert.match(initial, /<button[^>]*type="button"/)
  assert.equal(initial.match(/<button\b/g)?.length, 1)

  const stale = render(createElement(RequestError, { ...props, stale: true, retrying: true }))
  assert.ok(stale.includes(interfaceEn.request.stale))
  assert.ok(!stale.includes(interfaceEn.request.hint))
  assert.match(stale, /<button[^>]*aria-busy="true"/)
  assert.match(stale, /<button[^>]*disabled/)
})

test('loading state always announces itself, even when the label is not shown', () => {
  const section = render(createElement(LoadingState, { label: 'Loading teams' }))
  assert.match(section, /role="status"/)
  assert.match(section, /aria-live="polite"/)
  assert.match(section, /Loading teams/)
  assert.match(section, /data-loading-state="section"/)

  const inline = render(createElement(LoadingState, { variant: 'inline' }))
  assert.match(inline, /data-loading-state="inline"/)
  assert.match(inline, />Loading</, 'falls back to the shared translated label')
})

test('search input is named by its label and hides the magnifier icon', () => {
  const html = render(createElement(SearchInput, { label: 'Search teams', value: '', onChange: () => undefined }))
  assert.match(html, /aria-label="Search teams"/)
  assert.match(html, /placeholder="Search teams"/)
  assert.match(html, /type="search"/)
  assert.doesNotMatch(html, /Clear search/, 'no clear button while empty')

  const visible = render(
    createElement(SearchInput, { label: 'Find a team', visibleLabel: true, value: '', onChange: () => undefined })
  )
  assert.match(visible, /<label[^>]*>Find a team/, 'visible label is a real <label>')
  assert.doesNotMatch(visible, /aria-label="Find a team"/, 'no duplicate accessible name')

  const filled = render(createElement(SearchInput, { label: 'Search teams', value: 'tcp', onChange: () => undefined }))
  assert.match(filled, /aria-label="Clear search"/)
  const submitted = render(
    createElement(SearchInput, {
      label: 'Find a team',
      clearLabel: 'Clear team search',
      submitButton: true,
      value: 'tcp',
      onChange: () => undefined,
    })
  )
  assert.match(submitted, /<button[^>]*type="submit"[^>]*aria-label="Find a team"/)
  assert.match(submitted, /<button[^>]*type="button"[^>]*aria-label="Clear team search"/)
  for (const state of [{ readOnly: true }, { disabled: true }]) {
    const locked = render(createElement(SearchInput, { ...state, label: 'Search teams', value: 'tcp', onChange: () => undefined }))
    assert.doesNotMatch(locked, /Clear search/)
  }
})

test('section card is a labelled region with a real heading', () => {
  const html = render(createElement(SectionCard, { title: 'Workers', icon: mdiServer, actions: 'Refresh' }, 'Body'))
  assert.match(html, /^<section/)
  const labelledBy = html.match(/aria-labelledby="([^"]+)"/)?.[1]
  assert.ok(labelledBy, 'section references its heading')
  assert.match(html, new RegExp(`<h2[^>]*id="${labelledBy.replace(/[:]/g, '\\$&')}"`))

  const nested = render(createElement(SectionCard, { title: 'Detail', order: 3, density: 'sm' }, 'Body'))
  assert.match(nested, /<h3/)
  assert.match(nested, /data-density="sm"/)

  const untitled = render(createElement(SectionCard, null, 'Body'))
  assert.doesNotMatch(untitled, /aria-labelledby/)
})

test('metric renders the same label/value structure in both variants', () => {
  const compact = render(createElement(Metric, { label: 'Solves', value: 7 }))
  assert.match(compact, /Solves/)
  assert.match(compact, />7</)

  const card = render(
    createElement(Metric, { label: 'Workers', value: 3, helper: 'online', icon: mdiServer, variant: 'card' })
  )
  assert.match(card, /^<article/)
  assert.match(card, /online/)
  assert.match(card, /aria-hidden="true"/)
})
