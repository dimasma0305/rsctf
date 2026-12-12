import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture, guideSetup } from '../../tests/visual/overview-pages-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

async function openFixture(page, path, role = path.startsWith('/admin/') ? 'Admin' : 'User') {
  const writes = []
  await page.addInitScript({ content: guideSetup + ";localStorage.setItem('custom-theme','#7852df')" })
  await page.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.origin !== server.origin) return route.abort()
    const target = url.pathname.toLowerCase()
    if (!/^\/(api|hub)/.test(target)) return route.continue()
    const method = route.request().method()
    if (target.startsWith('/api/') && !['HEAD', 'GET'].includes(method)) writes.push(target)
    if (target === '/api/game/challenges') return route.fulfill({ json: { data: [], length: 0, total: 0 } })
    const result = fixture(target + url.search, method, 'normal', role)
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + path)
  return writes
}

async function checkLayout(page) {
  await page.addScriptTag({ path: axePath })
  const issues = await page.evaluate(async () =>
    (await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => [v.id, v.nodes[0].target])
  )
  expect(issues).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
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
      const range = document.createRange()
      range.selectNodeContents(node)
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

test('score preview, exact entry, keyboard and validation all update one draft', async ({ page }) => {
  const writes = await openFixture(page, '/admin/games/19/challenges/74')
  const group = page.getByRole('group', { name: 'Minimum Score Ratio' })
  const field = group.locator('input:visible')
  const slider = group.getByRole('slider', { name: 'Minimum Score Ratio' })
  const result = group.getByRole('status')
  const save = page.getByRole('button', { name: 'Save Changes', exact: true })
  await expect(page.getByRole('textbox', { name: /^Description/ })).toBeVisible()
  await expect(page.getByRole('switch', { name: /Blood Bonus/ })).toBeVisible()
  await expect(group.getByRole('button', { name: 'Reset' })).toBeVisible()
  await expect(group.getByRole('button', { name: 'Cancel' })).toBeVisible()
  await expect(field).toHaveValue('25')
  const room = await field.evaluate(el => {
    const style = getComputedStyle(el)
    return el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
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
