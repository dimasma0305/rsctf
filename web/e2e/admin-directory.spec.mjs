import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture as gameFixture } from '../../tests/visual/admin-navigation-fixtures.mjs'
import { fixture, uid } from '../../tests/visual/admin-operations-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

test('Private HTTP development offers verified enrollment on its configured origin', async ({ page, request }) => {
  const origin = process.env.RSCTF_DEV_WORKER_TEST_ORIGIN
  test.skip(!origin, 'requires a running Private HTTP development server')
  const { createHash } = await import('node:crypto')
  const token = 'fixture-only-enrollment'
  await page.route('**/api/**', async route => {
    const { pathname } = new URL(route.request().url())
    const method = route.request().method()
    if (pathname === '/api/admin/workers') {
      return route.fulfill({ json: method === 'GET' ? [] : {
        worker: { id: uid },
        enrollment: { workerId: uid, token, expiresAt: Date.now() + 60000 },
      } })
    }
    const result = fixture(pathname, method)
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(origin + '/admin/workers')
  await expect(page.getByText(/Use a trusted private network for HTTP enrollment/)).toBeVisible()
  await page.getByRole('button', { name: 'Add worker' }).click()
  await page.getByLabel('Worker name').fill('fixture')
  await page.getByRole('button', { name: 'Create worker' }).click()
  const dialog = page.getByRole('dialog').filter({ hasText: token })
  await expect(dialog).toBeVisible()
  for (const [platform, suffix, flag] of [['Linux', '', '--allow-http-from'], ['Windows', '.ps1', '-AllowHttpFrom']]) {
    await dialog.getByRole('tab', { name: new RegExp(platform) }).click()
    const command = dialog.getByRole('tabpanel')
    const script = await request.get(origin + '/install/worker' + suffix)
    expect(script.ok()).toBe(true)
    await expect(command).toContainText(createHash('sha256').update(await script.body()).digest('hex'))
    await expect(command).toContainText(flag)
    await expect(command).not.toContainText(token)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  }
})

test('remote HTTP keeps worker inventory usable without offering enrollment commands', async ({ page }) => {
  const origin = 'http://ctf.test'
  const reports = []
  await page.route(origin + '/**', async route => {
    const { pathname, search } = new URL(route.request().url())
    if (pathname === '/api/errors/report') reports.push(pathname)
    if (pathname === '/api/admin/workers' && route.request().method() === 'GET') {
      return route.fulfill({ json: [{
        id: uid, name: 'Event worker', administrativeState: 'Disabled', online: false,
        capacity: { slots: 2, cpuMillis: 2000, memoryBytes: 2147483648 },
      }] })
    }
    if (pathname.startsWith('/api/')) {
      const result = fixture(pathname, route.request().method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
    }
    return route.fulfill({ response: await route.fetch({ url: server.origin + pathname + search }) })
  })
  await page.goto(origin + '/admin/workers')
  const inventory = page.getByRole('region', { name: 'Worker inventory' })
  await expect(inventory.getByText('Event worker', { exact: true }).filter({ visible: true })).toBeVisible()
  await expect(page.getByText(/Open this page over HTTPS/)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Add worker' })).toHaveCount(0)
  await expect(page.getByText('Show verified uninstall commands')).toHaveCount(0)
  const search = inventory.getByRole('searchbox')
  await search.fill('absent')
  await expect(inventory.getByText('No workers match these filters')).toBeVisible()
  await search.press('Escape')
  await expect(search).toHaveValue('')
  const actions = inventory.getByRole('button', { name: 'Actions for Event worker' })
  if (page.viewportSize().width >= 992) {
    await actions.focus()
    await actions.press('Enter')
    await expect(page.getByRole('menuitem', { name: 'Issue new enrollment token' })).toBeDisabled()
    await page.keyboard.press('Escape')
  } else {
    await expect(inventory.getByRole('button', { name: 'New token' })).toBeDisabled()
  }
  await page.addScriptTag({ path: axePath })
  const violations = await page.evaluate(async () =>
    (await window.axe.run('main', { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id))
  expect(violations).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  expect(reports).toEqual([])
})

test('the games directory replaces its loader without showing an empty panel underneath', async ({ page }) => {
  let release
  const pending = new Promise(resolve => { release = resolve })
  await page.route('**/api/**', async route => {
    const url = new URL(route.request().url())
    const result = gameFixture(url.pathname + url.search, route.request().method())
    if (url.pathname === '/api/edit/games') await pending
    await route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  const workspace = page.locator('[data-admin-workspace]')
  const loading = workspace.locator('[data-loading-state="section"]')
  const panel = workspace.locator('.mantine-Paper-root').filter({ has: page.locator('table') })
  try {
    await page.goto(server.origin + '/admin/games')
    await expect(loading).toBeVisible()
    await expect(panel).toBeHidden()
  } finally {
    release()
  }
  await expect(loading).toBeHidden()
  await expect(panel).toBeVisible()
  await expect(panel.locator('a[href="/games/19"]').filter({ visible: true })).toBeVisible()
})

for (const directory of ['users', 'teams']) {
  test(directory + ' keeps the newest search, clears, pages and retries', async ({ page }) => {
    let releaseFirst
    const firstResponse = new Promise(resolve => { releaseFirst = resolve })
    let first = true
    let failPageTwo = true
    const collection = (name, total) => ({
      data: [directory === 'teams' ? { id: 1, name, members: [] } : { id: uid, userName: name, role: 'User' }],
      total, length: 1,
    })
    await page.addInitScript(uid => {
      for (const id of [uid, 'guest']) localStorage.setItem('rsctf-player-guide:' + id, JSON.stringify({
        interactiveEnabled: false, completedVersion: 5, seenFeatures: [], activeTourStep: null, tourPaused: true,
      }))
    }, uid)
    const base = '/api/admin/' + directory
    await page.route('**/api/**', async route => {
      const url = new URL(route.request().url())
      const path = url.pathname.toLowerCase()
      if (path === base + '/search') {
        const body = url.searchParams.get('hint') === 'absent' ? { data: [], length: 0, total: 0 } : collection('Search match', 1)
        return route.fulfill({ json: body })
      }
      if (path === base) {
        if (first) { first = false; await firstResponse }
        if (Number(url.searchParams.get('skip')) > 0) {
          if (failPageTwo) return route.fulfill({ status: 503, json: { title: 'Unavailable' } })
          return route.fulfill({ json: collection('Second page', 49) })
        }
        return route.fulfill({ json: collection('Initial page', 49) })
      }
      const result = fixture(path, route.request().method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
    })
    await page.goto(server.origin + '/admin/' + directory)
    await expect.poll(() => first).toBe(false)
    const search = page.getByRole('searchbox')
    const label = directory === 'teams' ? 'Search by name' : 'Search users'
    await expect(search).toHaveAccessibleName(label)
    await expect(page.getByRole('search').locator('label')).toHaveText(label)
    await search.fill('match')
    await search.press('Enter')
    const visibleName = name => page.getByText(name, { exact: true }).filter({ visible: true })
    try {
      await expect(visibleName('Search match')).toBeVisible()
    } finally {
      releaseFirst()
    }
    await page.waitForLoadState('networkidle')
    await expect(visibleName('Initial page')).toHaveCount(0)
    await expect(visibleName('Search match')).toBeVisible()
    await page.getByRole('button', { name: 'Clear search' }).click()
    await expect(search).toBeFocused()
    await expect(visibleName('Initial page')).toBeVisible()
    const next = page.getByRole('button', { name: 'Next page' })
    await next.focus()
    await next.press('Enter')
    const retry = page.getByRole('button', { name: 'Retry' })
    await expect(retry).toBeVisible()
    // Dismiss the persistent notice from the simulated 503 before using the compact layout.
    await page.getByRole('button', { name: 'Dismiss error report notice' }).click()
    failPageTwo = false
    await retry.click()
    await expect(visibleName('Second page')).toBeVisible()
    await page.addScriptTag({ path: axePath })
    const violations = await page.evaluate(async () => {
      const controls = Array.from(document.querySelectorAll('[role="search"], main nav')).filter(el => el.checkVisibility())
      return (await window.axe.run(controls, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id)
    })
    expect(violations).toEqual([])
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await search.fill('absent')
    await page.getByRole('search').getByRole('button', { name: label, exact: true }).click()
    await expect(page.getByRole('main').getByRole('status').filter({ hasText: 'No matches found' })).toBeVisible()
    await page.getByRole('main').getByText('Clear search', { exact: true }).click()
    await expect(search).toBeFocused()
    await expect(search).toHaveValue('')
    await expect(visibleName('Initial page')).toBeVisible()
  })
}
