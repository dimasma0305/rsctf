import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture as operations } from '../../tests/visual/admin-operations-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { fixture, guideSetup } from '../../tests/visual/overview-pages-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

async function openFixture(
  page, path, role = path.startsWith('/admin/') ? 'Admin' : 'User', accent = '#7852df', managed,
  competition = path === '/games/901/challenges' ? createCompetitionFixture() : null,
) {
  const writes = []
  await page.addInitScript({ content: guideSetup + `;localStorage.setItem('custom-theme',${JSON.stringify(accent)})` })
  await page.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.origin !== server.origin) return route.abort()
    const target = url.pathname.toLowerCase()
    if (!/^\/(api|hub)/.test(target)) return route.continue()
    const method = route.request().method()
    if (target.startsWith('/api/') && !['HEAD', 'GET'].includes(method)) writes.push(target)
    if (target === '/api/game/challenges') return route.fulfill({ json: { data: [], length: 0, total: 0 } })
    const fallback = path === '/admin/builds' ? operations : fixture
    const result = (await competition?.fixture(url.href, method)) ?? fallback(target + url.search, method, 'normal', role)
    if (target === '/api/config' && managed) {
      return route.fulfill({ json: { ...result.body, customTheme: managed } })
    }
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + path)
  return writes
}

test('bulk challenge actions work without the secure-context UUID API', async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(crypto, 'randomUUID', { value: undefined }))
  const path = '/api/edit/games/19/challenges'
  const list = fixture(path, 'GET').body.map(c => ({ ...c, configurationRevision: 7 }))
  const challenges = Promise.withResolvers()
  const requests = []
  const writes = await openFixture(page, '/admin/games/19/challenges', 'Admin', undefined, undefined, {
    fixture(url) {
      if (new URL(url).pathname === path) return challenges.promise
    },
  })
  await page.route('**' + path + '/bulk', route => {
    const body = route.request().postDataJSON()
    requests.push(body)
    return route.fulfill({ json: {
      operationId: body.operationId, state: 'Complete', configurationRevision: 8,
      outcomes: body.challengeIds.map(challengeId => ({ challengeId, status: 'Changed' })),
    } })
  })
  const select = page.getByRole('checkbox', { name: 'Select all', exact: true })
  const action = { name: 'Activate selected', exact: true }
  try {
    await expect(select).toBeDisabled()
    await expect(page.getByRole('button', action)).toHaveCount(0)
  } finally {
    challenges.resolve({ body: list })
  }
  await expect(select).toBeEnabled()
  await select.press('Space')
  await expect(select).toBeChecked()
  await expect(page.getByRole('button', action)).toBeEnabled()
  await page.getByRole('button', action).press('Enter')
  await page.getByRole('dialog').getByRole('button', action).press('Enter')
  await expect(select).not.toBeChecked()
  expect(requests).toEqual([{
    action: 'Enable', expectedRevision: 7, challengeIds: list.map(c => c.id),
    operationId: expect.stringMatching(/^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/i),
  }])
  expect(writes).toEqual([])
  await checkLayout(page)
})

async function checkLayout(page) {
  await page.addScriptTag({ path: axePath })
  const issues = await page.evaluate(async () =>
    (await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => [v.id, v.nodes[0].target])
  )
  expect(issues).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
}

test('challenge scoring requires a reason and lets the admin review then cancel without applying', async ({ page }) => {
  const path = '/api/edit/games/19/challenges/74'
  const detail = { ...fixture(path).body, isEnabled: true, originalScore: 500, scoreCurve: 'Standard' }
  const points = { settled: 500, projected: 500 }
  const preview = {
    previewId: '46c5e953-a060-4119-9b8c-2bc0422c8a81',
    gameTitle: 'Example event', challengeTitle: detail.title, currentType: detail.type,
    targetType: detail.type, conversion: null, expiresAt: Date.now() + 120000,
    teams: [{ teamId: 1, name: 'Example team', points, live: points, next: { settled: 0, projected: 0 },
      overall: 50, newOverall: 0, rank: 1, newRank: 2 }],
  }
  const writes = await openFixture(page, '/admin/games/19/challenges/74', 'Admin', undefined, undefined, {
    fixture(url) {
      const target = new URL(url).pathname.toLowerCase()
      if (target === path) return { body: detail }
      if (target === path + '/control') return { body: [] }
      if (target === path + '/control/preview') return { body: preview }
    },
  })
  const trigger = page.getByRole('button', { name: 'Scoring & type' })
  await trigger.focus()
  await trigger.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Scoring & type' })
  const review = dialog.getByRole('button', { name: 'Preview changes' })
  await expect(review).toBeDisabled()
  await dialog.getByLabel('Reason for the audit log').fill('Review a scoring correction')
  const request = page.waitForRequest('**' + path + '/control/preview')
  await review.click()
  expect((await request).postDataJSON()).toEqual({
    expectedRevision: detail.revision, reason: 'Review a scoring correction', change: { action: 'Reset' },
  })
  await expect(dialog.getByText('Example team')).toBeVisible()
  await expect(dialog.getByText(/Points 500 → 0/)).toBeVisible()
  await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused()
  await checkLayout(page)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(trigger).toBeFocused()
  expect(writes).toEqual([path + '/control/preview'])
})

// Read resolved colors so the assertions cover theme overrides and CSS variable precedence.
async function controlColors(page) {
  await expect(page.locator('html')).toHaveCSS('--mantine-color-custom-7', /.+/)
  return page.evaluate(() => {
    const probe = document.createElement('span')
    probe.hidden = true
    document.body.append(probe)
    const color = token => {
      probe.style.color = 'var(--' + token + ')'
      return getComputedStyle(probe).color
    }
    const colors = {
      fill: color('app-action-fill'), ink: color('app-action-ink'),
      positive: color('app-positive-fill'), danger: color('app-danger-text'), neutral: color('app-text-secondary'),
      positiveText: color('app-positive-text'),
      warning: color('app-warning-text'),
      off: color('app-subtle-surface'), muted: color('app-text-muted'),
      palette: color('mantine-color-custom-7'), brand: color('mantine-color-brand-7'),
    }
    probe.remove()
    return colors
  })
}

function contrast(first, second) {
  const luminance = rgb => {
    const [r, g, b] = rgb.match(/\d+/g).map(value => Number(value) / 255)
      .map(c => c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b
  }
  const [a, b] = [first, second].map(luminance)
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
}

test('language menu supports keyboard selection, internal scrolling and focus return', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const writes = await openFixture(page, '/games')
  const menu = page.getByRole('menu')
  const current = menu.getByRole('menuitemradio', { checked: true })
  const bahasa = menu.getByRole('menuitemradio', { name: 'Bahasa', exact: true })
  await page.getByRole('button', { name: /^Language.*English/ }).press('Enter')
  await expect(current).toHaveAccessibleName('English')
  await checkLayout(page)

  // Decorative flags must not interfere with text matching or accessible names.
  await page.keyboard.press('b')
  await expect(bahasa).toBeFocused()
  await page.keyboard.press('ArrowUp')
  await expect(menu.getByRole('menuitemradio', { name: '日本語', exact: true })).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(bahasa).toBeFocused()
  await expect(current).toHaveAccessibleName('English')
  await page.keyboard.press('Enter')
  await expect(menu).toBeHidden()
  await expect(page.locator('html')).toHaveAttribute('lang', 'id-id')
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem('language')))).toBe('id-ID')

  const trigger = page.getByRole('button', { name: /Bahasa/ })
  await expect(trigger).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(current).toHaveAccessibleName('Bahasa')
  await bahasa.press('End')
  const last = menu.getByRole('menuitemradio').last()
  await expect(last).toBeFocused()
  await expect(last).toContainText('MT')
  await expect(last).toBeInViewport({ ratio: 0.98 })
  if (page.viewportSize().width === 320) {
    expect((await last.boundingBox()).height).toBeGreaterThanOrEqual(44)
    await expect.poll(() => menu.evaluate(el => el.scrollTop)).toBeGreaterThan(0)
  }
  await page.keyboard.press('Escape')
  await expect(menu).toBeHidden()
  await expect(trigger).toBeFocused()
  expect(writes).toEqual([])
})

test('challenge search separates the saved option from the cursor and explains empty results', async ({ page }) => {
  const path = '/admin/games/19/challenges/75'
  const writes = await openFixture(page, path)
  const input = page.locator('[data-challenge-switcher]').getByRole('combobox')
  await expect(input).toHaveValue(/^#75 /)
  await input.click()
  const list = page.getByRole('listbox')
  const current = list.getByRole('option', { selected: true })
  await expect(current).toHaveText(/^#75 /)
  await expect(current.locator('svg')).toBeVisible()
  const rowHeight = (await current.boundingBox()).height
  expect(rowHeight).toBeGreaterThanOrEqual(page.viewportSize().width === 320 ? 44 : 36)
  await input.press('ArrowDown')
  const cursor = list.locator('[data-combobox-selected]')
  await expect(cursor).toHaveCSS('outline-style', 'solid')
  await expect(cursor).not.toHaveAttribute('aria-selected', 'true')
  await expect(current).toHaveText(/^#75 /)
  await input.fill('no-match-123467')
  await expect(list.getByRole('option', { name: 'Nothing found' })).toBeDisabled()
  await expect(input).not.toHaveAttribute('aria-activedescendant', /.+/)
  await checkLayout(page)
  await input.fill('#74')
  await input.press('ArrowDown')
  await expect(cursor).toHaveText(/^#74 /)
  await expect(input).toHaveAttribute('aria-activedescendant', await cursor.getAttribute('id'))
  await input.press('Escape')
  await expect(list).toBeHidden()
  await expect(input).toBeFocused()
  await input.press('Tab')
  await expect(input).toHaveValue(/^#75 /)
  expect(new URL(page.url()).pathname).toBe(path)
  expect(writes).toEqual([])
})

test('admin challenge cards stay compact and selection only targets search results', async ({ page }) => {
  const writes = await openFixture(page, '/admin/games/19/challenges')
  const cards = page.getByRole('article', { name: /^Navigation challenge / })
  await expect(cards).toHaveCount(3)
  if (page.viewportSize().width >= 1200) {
    // Leave enough vertical room for several rows without clipping longer titles.
    await expect(cards.first()).toBeVisible()
    expect((await cards.first().boundingBox()).height).toBeLessThan(120)
  }
  const search = page.getByRole('searchbox', { name: 'Find a challenge' })
  await search.fill('#75')
  await expect(cards).toHaveCount(1)
  await expect(cards).toHaveAccessibleName('Navigation challenge 75')
  await page.getByRole('checkbox', { name: 'Select all', exact: true }).check()
  await page.getByRole('button', { name: 'Reset filters' }).click()
  await expect(cards).toHaveCount(3)
  await expect(cards.getByRole('checkbox', { checked: true })).toHaveAccessibleName('Select challenge Navigation challenge 75')
  await page.getByRole('button', { name: 'More actions', exact: true }).press('Enter')
  await expect(page.getByRole('menuitem', { name: 'Refresh Scoreboard' })).toBeVisible()
  await page.keyboard.press('Escape')
  await checkLayout(page)
  expect(writes).toEqual([])
})

test('scrolling category filters keep the custom option check and support keyboard access', async ({ page }) => {
  const writes = await openFixture(page, '/admin/games/19/challenges')
  const field = page.getByPlaceholder('Show All', { exact: true })
  await field.click()
  const list = page.getByRole('listbox')
  await expect(list.getByRole('option').first()).toBeVisible()
  await checkLayout(page)
  await field.press('ArrowDown')
  await field.press('Enter')
  await expect(list).toBeHidden()
  await field.click()
  const selected = list.getByRole('option', { selected: true })
  await expect(selected.locator(':scope > svg')).toBeVisible()
  await checkLayout(page)
  const clear = page.getByRole('button', { name: 'Clear selection', exact: true })
  await field.press('Tab')
  await expect(list).toBeHidden()
  await expect(clear).toBeFocused()
  await expect(clear).toHaveCSS('outline-color', (await controlColors(page)).fill)
  const { width, height } = await clear.boundingBox()
  expect(Math.min(width, height)).toBeGreaterThanOrEqual(page.viewportSize().width === 320 ? 44 : 40)
  await clear.press('Enter')
  await expect(clear).toBeHidden()
  await expect(field).toBeFocused()
  await expect(field).toHaveValue('')
  expect(writes).toEqual([])
})

for (const hasTouch of [false, true]) {
  test.describe(hasTouch ? 'touch player filters' : 'pointer player filters', () => {
    test.use({ hasTouch })

    test('category choices are reachable without first scrolling the toolbar', async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'reduce' })
      const activate = control => hasTouch ? control.tap() : control.click()
      const writes = await openFixture(page, '/games/901/challenges')
      const trigger = page.locator('[data-challenge-filters]')
      await activate(trigger)
      const dialog = page.getByRole('dialog', { name: /^Filters\b/ })
      const field = dialog.locator('#challenge-category-filter')
      await expect(field).toBeInViewport({ ratio: 0.98 })
      await activate(field)
      const option = page.getByRole('option', { name: 'Crypto', exact: true })
      await expect(option).toBeInViewport({ ratio: 0.98 })
      await activate(option)
      await expect(field).toHaveValue('Crypto')
      await checkLayout(page)
      await field.press('Escape')
      await expect(dialog).toBeHidden()
      await expect(trigger).toBeFocused()
      expect(writes).toEqual([])
    })
  })
}

for (const scheme of ['light', 'dark']) {
  test(scheme + ' red event separates instance extension, destruction and connection tools', async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' })
    await page.addInitScript(value => localStorage.setItem('mantine-color-scheme-value', value), scheme)
    const game = createCompetitionFixture()
    game.config.renewalWindow = 10
    game.config.defaultLifetime = 30
    game.challenges[0].type = 'StaticContainer'
    const challenge = game.responses['/api/game/901/challenges/9001']
    challenge.type = 'StaticContainer'
    const writes = await openFixture(page, '/games/901/challenges#9001', 'User', '', '#e33f3d', game)
    await expect(page.locator('html')).toHaveAttribute('data-mantine-color-scheme', scheme)
    const { fill, ink, positive, danger, neutral, warning } = await controlColors(page)
    expect(positive).not.toBe(fill)
    expect(positive).not.toBe(danger)
    expect(contrast(positive, ink)).toBeGreaterThanOrEqual(4.5)
    await expect(page.locator('[data-guide="instance-start"]')).toHaveCSS('background-color', positive)

    const id = '11111111-0000-4000-8000-000000000001'
    game.config.portMapping = 'PlatformProxy'
    Object.assign(challenge.context, { instanceId: id, instanceEntry: id, closeTime: game.now + 300_000 })
    await page.route('**/api/proxy/' + id + '/capability', route =>
      route.fulfill({ json: { token: 'fixture', expiresAt: game.now + 600_000 } })
    )
    await page.reload()
    await page.getByText('WSS URL', { exact: true }).click({ timeout: 10000 })
    const extend = page.getByRole('button', { name: 'Extend', exact: true })
    const destroy = page.getByRole('button', { name: 'Destroy', exact: true })
    await expect(extend).toBeEnabled()
    await expect(extend).toHaveCSS('background-color', positive)
    await expect(extend).toHaveCSS('color', ink)
    await expect(destroy).toHaveCSS('color', danger)
    await expect(destroy).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)')
    await expect(page.getByText(/^00:\d\d:\d\d$/)).toHaveCSS('color', warning)
    const copy = page.locator('[data-guide="instance-copy"]')
    await expect(copy).toHaveCSS('color', neutral)
    const address = page.locator('[data-guide="instance-entry"]')
    await expect(address).toHaveValue(/^wss?:\/\//)
    expect(await address.evaluate(input => {
      // Some Chromium builds already exclude input padding from clientWidth.
      // Use the border box to count each inset exactly once.
      const css = getComputedStyle(input)
      return input.offsetWidth - parseFloat(css.borderLeftWidth) - parseFloat(css.borderRightWidth)
        - parseFloat(css.paddingLeft) - parseFloat(css.paddingRight)
    })).toBeGreaterThan(140)
    await page.evaluate(() => { navigator.clipboard.writeText = async text => { window.copied = text } })
    await copy.click({ timeout: 10000 })
    expect(await page.evaluate(() => window.copied)).toBe(await address.inputValue())
    for (const button of [extend, destroy]) {
      await expect(button.locator('svg[aria-hidden="true"]')).toBeVisible()
      expect(await button.locator('.mantine-Button-label').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
    }
    await extend.press('Tab')
    await expect(destroy).toBeFocused()
    await checkLayout(page)
    expect(writes).toEqual([])
  })
}

test('the color picker previews the administrator palette and follows keyboard selection', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' })
  const writes = await openFixture(page, '/admin/games', 'Admin', '', '#ca4e84')
  const { fill, palette, brand } = await controlColors(page)
  expect(palette).not.toBe(brand)
  const compact = page.viewportSize().width <= 320
  await page.locator(compact ? '[data-guide="more-navigation"]' : '[data-guide="account-menu"]').click()
  await page.getByText('Customize Color', { exact: true }).click()
  const picker = page.getByRole('dialog', { name: 'Customize Color' })
  const managed = picker.getByRole('radio', { name: 'Admin Provided' })
  const preview = picker.locator('.mantine-ColorSwatch-colorOverlay').nth(7)
  await expect(managed).toBeChecked()
  await expect(managed).toHaveCSS('background-color', fill)
  await expect(preview).toHaveCSS('background-color', palette)
  await managed.press('ArrowRight')
  await expect(picker.getByRole('radio', { name: 'Default' })).toBeChecked()
  await expect(preview).toHaveCSS('background-color', brand)
  await checkLayout(page)
  const close = picker.getByRole('button', { name: 'Close', exact: true })
  if (compact) {
    const bounds = await close.boundingBox()
    expect(Math.min(bounds.height, bounds.width)).toBeGreaterThanOrEqual(44)
  }
  await close.click()
  await expect(picker).toBeHidden()
  expect(writes).toEqual([])
})

for (const [scheme, accent] of [['light', '#ffff00'], ['dark', '#8962fa']]) {
  test(scheme + ' custom theme shares a legible palette across switches, checkboxes and primary actions', async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' })
    await page.addInitScript(value => localStorage.setItem('mantine-color-scheme-value', value), scheme)
    const writes = await openFixture(page, '/admin/settings?section=account', 'Admin', accent)
    const panel = page.locator('#settings-panel')
    const toggle = page.getByRole('switch', { name: /^Allow Register\b/ })
    const label = panel.locator('label').filter({ has: toggle })
    const track = label.locator('.mantine-Switch-track')
    const thumb = track.locator('.mantine-Switch-thumb')
    await expect(toggle).toBeChecked()
    await expect(page.locator('html')).toHaveAttribute('data-mantine-color-scheme', scheme)
    if (page.viewportSize().width > 900) {
      const trigger = page.locator('[data-guide="account-menu"]')
      await trigger.press('Enter')
      await expect(page.getByRole('menuitem', { name: 'Logout' })).toBeVisible()
      await checkLayout(page)
      await page.keyboard.press('Escape')
      await expect(trigger).toBeFocused()
    }
    const { fill, ink, off, muted, positiveText, warning, danger } = await controlColors(page)
    expect(contrast(fill, ink)).toBeGreaterThanOrEqual(4.5)
    expect(contrast(off, muted)).toBeGreaterThanOrEqual(3)
    expect(off).not.toBe(fill)
    // Mantine stretches the native input over its label, including the text.
    await label.click()
    await expect(toggle).not.toBeChecked()
    await expect(track).toHaveCSS('background-color', off)
    await expect(thumb).toHaveCSS('background-color', muted)
    await toggle.press('Tab')
    await page.keyboard.press('Shift+Tab')
    await expect(toggle).toBeFocused()
    await expect(track).toHaveCSS('outline-width', '2px')
    await page.keyboard.press('Space')
    await expect(toggle).toBeChecked()
    await expect(track).toHaveCSS('background-color', fill)
    await expect(thumb).toHaveCSS('background-color', ink)
    expect(await thumb.evaluate(el => getComputedStyle(el, '::before').content)).toBe('none')
    await checkLayout(page)

    await page.mouse.move(1, 1)
    await page.goto(server.origin + '/admin/games/19/challenges')
    const create = page.getByRole('button', { name: 'New Challenge', exact: true })
    const select = page.getByRole('checkbox', { name: 'Select all', exact: true })
    const mark = page.locator('.mantine-Checkbox-root').filter({ has: select }).locator('.mantine-Checkbox-icon')
    await expect(create).toBeEnabled()
    await expect(create).toHaveCSS('background-color', fill)
    await expect(create).toHaveCSS('color', ink)
    await expect(select).toBeEnabled()
    await expect(select).toHaveCSS('background-color', off)
    await select.press('Space')
    await expect(select).toBeChecked()
    await expect(select).toBeFocused()
    await expect(select).toHaveCSS('outline-width', '2px')
    await expect(select).toHaveCSS('background-color', fill)
    await expect(mark).toHaveCSS('color', ink)
    await expect(mark).toHaveCSS('opacity', '1')
    await expect(page.getByRole('button', { name: 'Activate selected', exact: true })).toHaveCSS('color', positiveText)
    await expect(page.getByRole('button', { name: 'Deactivate selected', exact: true })).toHaveCSS('color', warning)
    await expect(page.getByRole('button', { name: 'Delete selected' })).toHaveCSS('color', danger)
    const box = page.getByRole('checkbox', { name: /^Select challenge / }).first()
    if (page.viewportSize().width <= 320) {
      // The visible square stays small. Its reserved outer edge is tappable.
      const target = page.locator('.mantine-Checkbox-body').filter({ has: box }).first()
      await target.click({ position: { x: 3, y: 22 }, timeout: 5000 })
      await expect(box).not.toBeChecked()
      await expect(select).toHaveAttribute('data-indeterminate', 'true')
      await expect(select).toHaveCSS('background-color', fill)
    }
    await checkLayout(page)
    expect(writes).toEqual([])
  })
}

for (const [path, catalog, name] of [['/games', 'event', 'Clear event search'], ['/challenges', 'challenge', 'Clear challenge search']]) {
  test(catalog + ' query clears by Escape or button without losing focus', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'light', reducedMotion: 'reduce' })
    const writes = await openFixture(page, path)
    const search = page.locator('input[aria-controls="' + catalog + '-catalog-results"]')
    const clear = page.getByRole('button', { name, exact: true })
    const joined = page.getByRole('radio', { name: 'Joined', exact: true })
    if (catalog === 'event') await page.locator('label').getByText('Joined', { exact: true }).click()
    await search.fill('Packet')
    if (catalog === 'event') {
      await expect(page.getByRole('search').getByRole('status')).toHaveText('1 matching event for “Packet”')
    }
    await expect(clear).toBeVisible()
    const size = page.viewportSize().width <= 320 ? 44 : 40
    const box = await clear.boundingBox()
    expect(box.width).toBeGreaterThanOrEqual(size)
    expect(box.height).toBeGreaterThanOrEqual(size)
    await checkLayout(page)
    await search.press('Escape')
    await expect(search).toHaveValue('')
    await expect(search).toBeFocused()
    await expect(clear).toHaveCount(0)
    await search.fill('event')
    await clear.click()
    await expect(search).toHaveValue('')
    await expect(search).toBeFocused()
    if (catalog === 'event') await expect(joined).toBeChecked()
    expect(writes).toEqual([])
  })
}

test('page search distinguishes pointer from keyboard and clears before closing', async ({ page }) => {
  const writes = await openFixture(page, '/games')
  const button = page.locator('[data-workspace-bar]').getByRole('button', { name: 'Search pages' })
  const field = page.locator('input[aria-controls="workspace-search-results"]')
  await button.click()
  await expect(field).toBeFocused()
  await expect(field).toHaveCSS('border-top-width', '1px')
  await expect(field).toHaveCSS('outline-style', 'none')
  await field.pressSequentially('team')
  await expect(field).toHaveCSS('outline-style', 'none')
  await field.press('Escape')
  await expect(field).toHaveValue('')
  await expect(field).toBeFocused()
  await field.press('Escape')
  await expect(field).toBeHidden()
  await expect(button).toBeFocused()
  await page.keyboard.press('Control+k')
  await expect(field).toBeFocused()
  await expect(field).toHaveCSS('outline-style', 'solid')
  await expect(field).toHaveCSS('outline-width', '2px')
  await expect(field).toHaveCSS('outline-offset', '2px')
  await field.press('ArrowDown')
  await expect(page.locator('#workspace-search-results a').first()).toBeFocused()
  await page.keyboard.press('ArrowUp')
  await expect(field).toBeFocused()
  await expect(field).toHaveCSS('outline-width', '2px')
  await field.click()
  await expect(field).toHaveCSS('outline-style', 'none')
  await checkLayout(page)
  expect(writes).toEqual([])
})

test('sign-in gives the password field a single ring and keeps focus visible in forced colors', async ({ page }) => {
  const writes = await openFixture(page, '/account/login', 'Guest')
  const username = page.locator('input[autocomplete="username"]')
  const password = page.locator('input[autocomplete="current-password"]')
  const border = page.locator('.mantine-Input-input').filter({ has: password })
  await username.click()
  await username.press('Tab')
  await expect(password).toBeFocused()
  await expect(password).toHaveCSS('outline-style', 'none')
  await expect(border).toHaveCSS('outline-style', 'solid')
  await expect(border).toHaveCSS('outline-width', '2px')
  await password.click()
  await expect(border).toHaveCSS('outline-style', 'none')
  await page.emulateMedia({ forcedColors: 'active' })
  await expect(border).toHaveCSS('outline-style', 'solid')
  expect(writes).toEqual([])
})

test('dashboard period names stay on one line at desktop and compact widths', async ({ page }) => {
  const writes = await openFixture(page, '/admin/dashboard')
  const periods = page.locator('.mantine-SegmentedControl-label')
  await expect(periods).toHaveCount(4)
  for (const label of await periods.all()) {
    const lines = await label.evaluate(node => {
      // A label range also includes the wrapper box. Its top can differ from
      // the glyphs' top even on a single line, depending on the font.
      const text = document.createTreeWalker(node, NodeFilter.SHOW_TEXT).nextNode()
      if (!text) return 0
      const range = document.createRange()
      range.selectNodeContents(text)
      return new Set(Array.from(range.getClientRects(), rect => rect.top)).size
    })
    expect(lines).toBe(1)
  }
  await checkLayout(page)
  expect(writes).toEqual([])
})

test('short events retain a named tap target without cropped labels', async ({ page }) => {
  const writes = await openFixture(page, '/games')
  const bars = page.locator('section[aria-labelledby="event-schedule-title"] [role=listitem] a[aria-label]')
  await expect(bars.first()).toBeAttached()
  const bar = bars.filter({ hasText: 'Packet League' }).first()
  await expect(bar).toHaveAccessibleName(/Packet League/)
  const box = await bar.boundingBox()
  expect(box.width).toBeGreaterThanOrEqual(44)
  expect(box.height).toBeGreaterThanOrEqual(44)
  expect(box.width).toBeLessThan(96)
  await expect(bar.locator('span:visible')).toHaveCount(0)
  expect(writes).toEqual([])
})

test('attachment choices are a single keyboard group and cancelling clear keeps the draft', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const writes = await openFixture(page, '/admin/games/19/challenges/74/flags', 'Admin', '#18bba5')
  const empty = page.getByRole('status').filter({ hasText: 'No flags yet' })
  await expect(empty).toBeVisible()
  expect(await empty.locator('svg').evaluate(icon => {
    const frame = icon.parentElement.getBoundingClientRect()
    const box = icon.getBoundingClientRect()
    return box.left > frame.left && box.top > frame.top && box.right < frame.right && box.bottom < frame.bottom
  })).toBe(true)
  const group = page.getByRole('radiogroup', { name: /Attachment Type/ })
  const none = group.getByRole('radio', { name: 'None' })
  const local = group.getByRole('radio', { name: 'Local file' })
  const remote = group.getByRole('radio', { name: 'Remote URL' })
  const link = page.getByRole('textbox', { name: 'Attachment Link' })
  const labels = group.locator('.mantine-Chip-label')
  await expect(none).toBeChecked()
  await expect(link).toBeHidden()
  const upload = page.getByRole('button', { name: 'Upload', exact: true })
  await expect(upload).toBeHidden()
  const positions = () => labels.evaluateAll(nodes => nodes.map(el => [el.offsetLeft, el.offsetTop, el.offsetWidth]))
  const initial = await positions()
  if (page.viewportSize().width === 320) {
    expect(await labels.evaluateAll(nodes => nodes.every(el => el.offsetHeight >= 44))).toBe(true)
  }
  await none.press('ArrowRight')
  await expect(local).toBeChecked()
  await expect(local).toBeFocused()
  await expect(labels.filter({ hasText: 'Local file' })).toHaveCSS('outline-width', '2px')
  await expect(upload).toBeEnabled()
  await local.press('ArrowRight')
  await expect(remote).toBeChecked()
  await expect(upload).toBeHidden()
  await expect(link).toBeEditable()
  expect(await positions()).toEqual(initial)
  await checkLayout(page)
  await remote.press('ArrowLeft')
  await local.press('ArrowLeft')
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  await expect(local).toBeChecked()
  expect(writes).toEqual([])
})

test('attachment editor offers a read-only retry when the list fails to load', async ({ page }) => {
  const path = '/admin/games/19/challenges/74/flags'
  const writes = await openFixture(page, path)
  const empty = page.getByText('No flags yet')
  await expect(empty).toBeVisible()
  await page.route('**/api/edit/games/19/challenges/74/flags?*', route =>
    route.fulfill({ status: 400, json: {} }), { times: 1 })
  await page.reload()
  const alert = page.getByRole('alert').filter({ hasText: 'Could not load flags' })
  await expect(alert).toBeVisible()
  await expect(empty).toBeHidden()
  await alert.getByRole('button', { name: 'Retry' }).press('Enter')
  await expect(alert).toBeHidden()
  await expect(empty).toBeVisible()
  expect(writes).toEqual([])
})

test('build tabs show the active panel and keyboard focus independently', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const writes = await openFixture(page, '/admin/builds')
  const log = page.getByRole('tab', { name: 'Build log' })
  const images = page.getByRole('tab', { name: 'Images on disk' })
  await expect(log).toHaveAttribute('aria-selected', 'true')
  const counters = page.locator('[data-build-workspace] button[aria-pressed]')
  await expect(counters).toHaveCount(4)
  await expect(counters.locator('p, div')).toHaveCount(0)
  if (page.viewportSize().width === 320) expect((await log.boundingBox()).height).toBeGreaterThanOrEqual(44)
  await log.press('ArrowRight')
  await expect(images).toBeFocused()
  await expect(images).toHaveAttribute('aria-selected', 'true')
  await expect(images).toHaveCSS('outline-width', '2px')
  await expect(images).toHaveCSS('border-bottom-color', (await controlColors(page)).fill)
  await images.press('ArrowLeft')
  await expect(log).toBeFocused()
  await expect(log).toHaveAttribute('aria-selected', 'true')
  await checkLayout(page)
  expect(writes).toEqual([])
})

test('guide details keep focus and expose the open state to the keyboard', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const writes = await openFixture(page, '/guide')
  const control = page.locator('[aria-labelledby="guide-details-title"] .mantine-Accordion-control').first()
  await control.press('Enter')
  await expect(control).toBeFocused()
  await expect(control).toHaveAttribute('aria-expanded', 'true')
  await expect(control).toHaveCSS('outline-width', '2px')
  await expect(control.locator('.mantine-Accordion-chevron')).toHaveCSS('color', (await controlColors(page)).fill)
  await checkLayout(page)
  await control.press('Space')
  await expect(control).toHaveAttribute('aria-expanded', 'false')
  expect(writes).toEqual([])
})

test('deadline picker keeps date selection, time focus and clearing accessible', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light', reducedMotion: 'reduce' })
  await page.addInitScript(() => localStorage.setItem('mantine-color-scheme-value', 'light'))
  const writes = await openFixture(page, '/admin/games/19/challenges/74', 'Admin', '#ffff00')
  const trigger = page.getByRole('button', { name: /^Deadline/ })
  const picker = page.locator('[data-dates-dropdown]')
  const days = picker.locator('.mantine-DateTimePicker-day:not([data-outside])')
  const { fill, ink } = await controlColors(page)
  await trigger.press('Enter')
  // Mid-month dates always exist, independent of the fixture date and locale.
  await days.filter({ hasText: /^15$/ }).press('ArrowRight')
  const next = days.filter({ hasText: /^16$/ })
  await expect(next).toBeFocused()
  await expect(next).toHaveCSS('outline-width', '2px')
  await page.keyboard.press('Enter')
  await expect(next).toHaveCSS('background-color', fill)
  await expect(next).toHaveCSS('color', ink)
  const hour = picker.getByRole('spinbutton', { name: /^hour/i })
  const minute = picker.getByRole('spinbutton', { name: /^minute/i })
  await expect(hour).toBeFocused()
  await expect(hour).toHaveCSS('background-color', fill)
  await expect(hour).toHaveCSS('color', ink)
  await hour.press('Home')
  await hour.press('ArrowRight')
  await expect(minute).toBeFocused()
  await minute.press('End')
  await expect(minute).toHaveValue('59')
  await expect(picker.getByRole('button', { name: 'Confirm' })).toBeInViewport()
  const bounds = await picker.boundingBox()
  expect(bounds.x).toBeGreaterThanOrEqual(0)
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize().width)
  expect(await picker.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await checkLayout(page)
  await minute.press('Enter')
  await expect(picker).toBeHidden()
  await expect(trigger).toBeFocused()
  await page.keyboard.press('Tab')
  const field = page.locator('.mantine-Input-wrapper').filter({ has: trigger })
  await expect(field.getByRole('button', { name: 'Clear selection' })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(trigger).toBeFocused()
  await expect(trigger).toHaveText('No deadline')
  expect(writes).toEqual([])
})

test('score preview, exact entry, keyboard and validation all update one draft', async ({ page }) => {
  const writes = await openFixture(page, '/admin/games/19/challenges/74')
  const group = page.getByRole('group', { name: 'Minimum Score Ratio' })
  const field = group.locator('input:visible')
  const slider = group.getByRole('slider', { name: 'Minimum Score Ratio' })
  const result = group.getByRole('status')
  const save = page.getByRole('button', { name: 'Save Changes', exact: true })
  await expect(page.getByRole('textbox', { name: /^Description/ })).toBeVisible()
  await expect(page.getByRole('switch', { name: /Use event blood bonuses/ })).toBeVisible()
  await expect(group.getByRole('button', { name: 'Reset' })).toBeVisible()
  await expect(group.getByRole('button', { name: 'Cancel' })).toBeVisible()
  await expect(field).toHaveValue('25')
  const room = await field.evaluate(el => {
    const style = getComputedStyle(el)
    // Start at the border box. Chromium versions differ on whether text input
    // clientWidth already excludes the padding used by the percent suffix.
    return el.getBoundingClientRect().width
      - parseFloat(style.borderLeftWidth) - parseFloat(style.borderRightWidth)
      - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
  })
  expect(room).toBeGreaterThan(40)
  await page.getByLabel(/^Score\s*\*$/).fill('503')
  await expect(result).toHaveText('Min score: 125pts')
  await slider.press('ArrowRight')
  await expect(field).toHaveValue('26')
  await expect(result).toHaveText('Min score: 130pts')
  await slider.press('End')
  await expect(field).toHaveValue('100')
  await slider.press('Home')
  await expect(field).toHaveValue('0')
  await field.fill('12.5')
  await expect(slider).toHaveAttribute('aria-valuetext', '12.5%')
  await expect(result).toHaveText('Min score: 62pts')
  for (const value of ['', '101']) {
    await field.fill(value)
    await expect(field).toHaveAttribute('aria-invalid', 'true')
    await expect(field).toHaveAccessibleDescription('Enter a percentage from 0 to 100.')
    await expect(save.first()).toBeDisabled()
    await expect(save.last()).toBeDisabled()
  }
  await checkLayout(page)
  await group.getByRole('button', { name: 'Reset' }).click()
  await expect(field).toHaveValue('1')
  await group.getByRole('button', { name: 'Cancel' }).click()
  await expect(field).toHaveValue('25')
  await expect(result).toHaveText('Min score: 125pts')
  await expect(save.first()).toBeEnabled()
  expect(writes).toEqual([])

  // Only the explicit save should send the draft, as a ratio and with its original revision.
  const updates = []
  const endpoint = '/api/edit/games/19/challenges/74'
  let saved = fixture(endpoint).body
  await page.route(server.origin + endpoint, async route => {
    // SWR revalidates the detail after saving. Serve the newly committed revision on that read.
    if (route.request().method() === 'GET') return route.fulfill({ json: saved })
    if (route.request().method() !== 'PUT') return route.fallback()
    const { originalScore, minScoreRate, expectedRevision } = route.request().postDataJSON()
    updates.push({ originalScore, minScoreRate, expectedRevision })
    saved = { ...saved, originalScore, minScoreRate, revision: saved.revision + 1 }
    return route.fulfill({ json: saved })
  })
  await field.fill('12.5')
  await save.last().click()
  await expect(page.getByRole('status').filter({ hasText: 'All changes saved' })).toBeVisible()
  expect(updates).toEqual([{ originalScore: 503, minScoreRate: 0.125, expectedRevision: 1 }])
  await group.getByRole('button', { name: 'Reset' }).click()
  await group.getByRole('button', { name: 'Cancel' }).click()
  await expect(field).toHaveValue('12.5')
  expect(updates).toHaveLength(1)
  expect(writes).toEqual([])
})

test.describe('touch scoring editor', () => {
  test.use({ hasTouch: true })
  test('tapping a field keeps a single border and Tab restores the keyboard ring', async ({ page }) => {
    const writes = await openFixture(page, '/games')
    const field = page.locator('input[aria-controls="event-catalog-results"]')
    await field.tap()
    await expect(field).toBeFocused()
    await expect(field).toHaveCSS('outline-style', 'none')
    await expect(field).not.toHaveCSS('box-shadow', 'none')
    await field.press('Tab')
    await page.keyboard.press('Shift+Tab')
    await expect(field).toBeFocused()
    await expect(field).toHaveCSS('outline-style', 'solid')
    await expect(field).toHaveCSS('outline-width', '2px')
    await expect(field).toHaveCSS('box-shadow', 'none')
    expect(writes).toEqual([])
  })

  test('long translations leave Cancel reachable above the save bar', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('language', JSON.stringify('fr-FR')))
    const writes = await openFixture(page, '/admin/games/19/challenges/74')
    const group = page.getByRole('group', { name: 'Ratio du score minimum' })
    const field = group.locator('input:visible')
    await field.fill('101')
    await expect(field).toHaveAttribute('aria-invalid', 'true')
    await group.scrollIntoViewIfNeeded()
    const cancel = group.getByRole('button').last()
    await expect.poll(() => cancel.evaluate(el => {
      const rect = el.getBoundingClientRect()
      return el.contains(document.elementFromPoint(rect.x + rect.width / 2, rect.bottom - 2))
    })).toBe(true)
    await cancel.tap()
    await expect(field).toHaveValue('25')
    expect(writes).toEqual([])
  })
})
