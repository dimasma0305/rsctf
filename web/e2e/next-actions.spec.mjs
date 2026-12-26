import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture, player } from '../../tests/visual/full-layout-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
const guide = `localStorage.setItem('language', JSON.stringify('en-US')); localStorage.setItem('rsctf-player-guide:${player.profile.userId}', JSON.stringify({interactiveEnabled:false,completedVersion:5,seenFeatures:[]}))`
let server
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

async function open(page, path, { role = 'User', game = {}, responses = {}, language } = {}) {
  await page.addInitScript({ content: guide })
  if (language) await page.addInitScript(value => localStorage.setItem('language', JSON.stringify(value)), language)
  await page.route('**/*', route => {
    const url = new URL(route.request().url())
    if (url.origin !== server.origin) return route.abort()
    if (!/^\/(api|hub)/.test(url.pathname)) return route.continue()
    const key = url.pathname.toLowerCase()
    if (key in responses) return route.fulfill({ json: responses[key] })
    const result = fixture(url.pathname + url.search, route.request().method(), role)
    const body = key === '/api/game/901' ? { ...result.body, ...game } : result.body
    return route.fulfill({ status: result.status ?? 200, json: body ?? {} })
  })
  await page.goto(server.origin + path)
}

const filled = scope => scope.locator('.mantine-Button-root[data-variant="filled"], .mantine-Button-root:not([data-variant])')

async function expectAccessible(page) {
  // Contrast is only meaningful once the page has finished fading in.
  await page.waitForFunction(() => document.getAnimations().every(
    animation => animation.playState !== 'running' || animation.effect?.getComputedTiming().iterations === Infinity
  ))
  await page.addScriptTag({ path: axePath })
  expect(await page.evaluate(async () => {
    const wcag = await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })
    const names = await window.axe.run({ runOnly: ['label-content-name-mismatch'] })
    return [...wcag.violations, ...names.violations].map(v => v.id)
  })).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
}

/** The action is reachable without scrolling and clear of the mobile dock. */
async function expectAboveFold(page, action) {
  const box = await action.boundingBox()
  const dock = page.locator('[data-guide-boundary="mobile-dock"]')
  const fold = ((await dock.count()) ? (await dock.boundingBox())?.y : undefined) ?? page.viewportSize().height
  expect(box.y + box.height).toBeLessThanOrEqual(fold)
}

const HOUR = 3_600_000
const landingCases = [
  { name: 'an approved player opens challenges', game: {}, primary: 'Challenges' },
  { name: 'a poster stays clear of the main action', game: { poster: 'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg"/>' }, primary: 'Challenges' },
  { name: 'a finished event leads to the scoreboard', game: { start: Date.now() - 3 * HOUR, end: Date.now() - HOUR }, primary: 'Scoreboard' },
  { name: 'a new player joins', game: { status: 'Unsubmitted' }, primary: /./ },
]
for (const { name, game, primary } of landingCases) {
  test(`event page has one main action: ${name}`, async ({ page }) => {
    await open(page, '/games/901', { game })
    const hero = page.locator('section[aria-labelledby="event-title"]')
    await expect(hero.getByRole('heading', { level: 1, name: 'Intechfest 2026' })).toBeVisible()
    await expect(filled(hero)).toHaveCount(1)
    await expect(filled(hero)).toHaveText(primary)
    await expect(hero.locator('[data-participation="Accepted"]')).toHaveCount(game.status ? 0 : 1)
    if (!game.status) await expect(hero.getByRole('link', { name: 'Challenges' })).toBeVisible()
    await expectAboveFold(page, filled(hero))
    await expectAccessible(page)
  })
}

test('an approved player waiting for the start sees status, not a disabled button', async ({ page }) => {
  await open(page, '/games/901', { game: { start: Date.now() + HOUR, end: Date.now() + 2 * HOUR } })
  const hero = page.locator('section[aria-labelledby="event-title"]')
  await expect(hero.locator('[data-participation="Accepted"]')).toBeVisible()
  await expect(hero.getByRole('button')).toHaveCount(0)
  await expect(hero.getByRole('link')).toHaveCount(0)
})

test('breadcrumbs name the event and link back to the list', async ({ page }) => {
  let reads = 0
  page.on('request', request => { if (new URL(request.url()).pathname === '/api/game/901') reads++ })
  await open(page, '/games/901')
  const crumbs = page.getByRole('navigation', { name: 'Breadcrumbs' })
  await expect(crumbs.locator('[aria-current=page]')).toHaveText('Intechfest 2026')
  expect(reads).toBe(1)
  // Phones keep only the parent link and the current page.
  const home = crumbs.getByRole('link', { name: 'Player workspace' })
  if (page.viewportSize().width === 320) await expect(home).toBeHidden()
  else await expect(home).toBeVisible()
  const events = crumbs.getByRole('link', { name: 'Events' })
  expect((await events.boundingBox()).height).toBeGreaterThanOrEqual(page.viewportSize().width === 320 ? 44 : 24)
  await events.click()
  await expect(page).toHaveURL(/\/games$/)
  await expect(crumbs.locator('[aria-current=page]')).toHaveText('Events')
})

test('empty team and challenge pages offer one way forward', async ({ page }) => {
  await open(page, '/teams')
  await expect(page.getByRole('button', { name: 'Create Team' })).toHaveCount(1)
  await expect(page.getByRole('button', { name: 'Join Team' })).toHaveCount(1)
  await page.goto(server.origin + '/challenges')
  await expect(page.getByRole('link', { name: 'Browse events' })).toHaveAttribute('href', '/games')
  const search = page.getByRole('searchbox', { name: 'Search challenges' }).or(page.getByLabel('Search challenges', { exact: true })).first()
  await search.fill('nothing')
  await page.getByRole('button', { name: 'Reset filters' }).click()
  await expect(search).toHaveValue('')
  await expect(search).toBeFocused()
  await expectAccessible(page)
})

test('a missing page keeps its address and offers a way back', async ({ page }) => {
  await open(page, '/missing/page')
  await expect(page.getByRole('heading', { level: 1, name: 'Page does not exist' })).toBeVisible()
  await expect(page).toHaveURL(/\/missing\/page$/)
  await expectAboveFold(page, page.getByRole('link', { name: 'Back to home' }))
  await expectAccessible(page)
  await page.getByRole('link', { name: 'Back to home' }).click()
  await expect(page).toHaveURL(server.origin + '/')
})

test('post content nests under the post title', async ({ page }) => {
  await open(page, '/posts/00000001')
  await expect(page.getByRole('heading', { level: 2, name: 'Schedule' })).toBeVisible()
  await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1)
})

test('confirmation buttons name the action they run', async ({ page }) => {
  await open(page, '/posts/00000001/edit', { role: 'Admin' })
  await expect(page.getByRole('heading', { level: 1, name: 'Edit Post', exact: true })).toBeVisible()
  await expect(filled(page.locator('#main-content'))).toHaveText(['Save Post'])
  await page.getByRole('button', { name: 'Delete Post' }).click()
  const dialog = page.getByRole('dialog', { name: 'Delete Post' })
  await expect(dialog.getByRole('button', { name: 'Delete Post' })).toBeVisible()
  await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused()
  await expectAccessible(page)
})

test('an open challenge shows its whole name', async ({ page }) => {
  await open(page, '/games/901/challenges')
  await page.getByRole('link', { name: /Challenge 006/ }).first().click()
  const title = page.getByRole('dialog').getByRole('heading', { level: 2, name: 'Challenge 006', exact: true })
  await expect(title).toBeVisible()
  expect(await title.evaluate(el => el.scrollHeight <= el.clientHeight + 1 && el.scrollWidth <= el.clientWidth)).toBe(true)
  await expectAccessible(page)
})

test('the profile page is the current breadcrumb', async ({ page }) => {
  await open(page, '/account/profile')
  await expect(page.getByRole('navigation', { name: 'Breadcrumbs' }).locator('[aria-current="page"]')).toHaveText('Profile')
})

test('player pages stay readable in Indonesian', async ({ page }) => {
  await open(page, '/games/901', { language: 'id-ID' })
  await expect(page.getByRole('heading', { level: 2, name: 'Pengarahan event' })).toBeVisible()
  await expect(page.locator('[data-participation]')).toHaveText('Disetujui')
  expect(await page.locator('[data-guide-boundary="mobile-dock"] .mantine-Text-root').evaluateAll(
    labels => labels.filter(label => label.checkVisibility() && label.scrollWidth > label.clientWidth).map(label => label.textContent)
  )).toEqual([])
  await expectAccessible(page)
  await page.goto(server.origin + '/challenges')
  await expect(page.getByRole('heading', { level: 1, name: 'Challenge saya' })).toBeVisible()
  await expectAccessible(page)
})

test('repeated admin links say which record they open', async ({ page }) => {
  await open(page, '/admin/games/901/readiness', { role: 'Admin' })
  await expect(page.getByRole('link', { name: /: Latest build results$/ })).toBeVisible()
  await expectAccessible(page)
  await page.goto(server.origin + '/admin/builds')
  await expect(page.getByRole('heading', { level: 1, name: 'Builds' })).toBeVisible()
  if (page.viewportSize().width === 320) await expect(page.getByRole('button', { name: 'View log: Tower of Babel' }).first()).toBeVisible()
  await expectAccessible(page)
})
