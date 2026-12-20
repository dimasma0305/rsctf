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

test('network addresses save only the selected approved IPs in platform settings', async ({ page }) => {
  const approved = ['192.168.70.5', '10.1.0.2']
  let selected = [approved[0]]
  const writes = []
  await page.route('**/api/**', async route => {
    const { pathname } = new URL(route.request().url())
    if (pathname === '/api/admin/config' && route.request().method() === 'PUT') {
      const body = route.request().postDataJSON()
      writes.push(body)
      selected = body.networkIps
      return route.fulfill({ json: { revision: 2, operationId: body.operationId } })
    }
    const result = gameFixture(pathname, route.request().method())
    const json = pathname === '/api/admin/config'
      ? { ...result.body, revision: 1 + writes.length, approvedNetworkIps: approved, networkIps: selected }
      : result.body ?? {}
    return route.fulfill({ status: result.status ?? 200, json })
  })
  await page.goto(server.origin + '/admin/settings?section=platform')
  const first = page.getByLabel(approved[0], { exact: true })
  const second = page.getByLabel(approved[1], { exact: true })
  await expect(first).toBeChecked()
  await first.press('Space')
  await second.press('Space')
  await page.getByRole('button', { name: /^Save/i }).click()
  await expect.poll(() => writes.length).toBe(1)
  expect(writes[0].networkIps).toEqual([approved[1]])
  expect(writes[0]).not.toHaveProperty('approvedNetworkIps')
  await page.reload()
  await expect(first).not.toBeChecked()
  await expect(second).toBeChecked()
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.addScriptTag({ path: axePath })
  const violations = await page.evaluate(async () =>
    (await window.axe.run('#settings-panel', { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id))
  expect(violations).toEqual([])
})

test('Private HTTP development offers verified enrollment on its configured origin', async ({ page, request }) => {
  const origin = process.env.RSCTF_DEV_WORKER_TEST_ORIGIN
  test.skip(!origin, 'requires a running Private HTTP development server')
  const { createHash } = await import('node:crypto')
  const token = 'fixture-only-enrollment'
  await page.route('**/api/**', async route => {
    const { pathname } = new URL(route.request().url())
    const method = route.request().method()
    if (pathname === '/api/admin/config') {
      return route.fulfill({ json: { networkIps: [new URL(origin).hostname] } })
    }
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
  const banner = page.getByText(/Use a trusted private network for HTTP enrollment/)
  await expect(banner).toBeVisible()
  await expect(banner).toContainText(`${new URL(origin).hostname}:`)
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
    await expect(command).toContainText(origin)
    await expect(command).not.toContainText(token)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  }
})

test('worker enrollment and connection status remain distinct before the first platform report', async ({ page }) => {
  let enrolled = false
  let reported = false
  let online = false
  await page.route('**/api/**', async route => {
    const { pathname } = new URL(route.request().url())
    if (pathname === '/api/admin/workers') {
      return route.fulfill({ json: [{
        id: uid, name: 'Enrollment QA', administrativeState: 'Enabled', online,
        certificateSerial: enrolled ? 'fixture-certificate' : null,
        platformOs: reported ? 'linux' : null, architecture: reported ? 'amd64' : null,
        runtimeKind: reported ? 'docker' : null,
        capacity: { slots: 2, cpuMillis: 2000, memoryBytes: 2147483648 },
      }] })
    }
    const result = fixture(pathname, route.request().method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + '/admin/workers')
  const inventory = page.getByRole('region', { name: 'Worker inventory' })
  const visible = text => inventory.getByText(text, { exact: true }).filter({ visible: true })
  await expect(visible('Awaiting enrollment')).toBeVisible()
  await expect(visible('Offline')).toBeVisible()
  enrolled = true
  await page.reload()
  await expect(visible('Enrolled · awaiting platform report')).toBeVisible()
  await expect(visible('Awaiting enrollment')).toHaveCount(0)
  await expect(visible('Offline')).toBeVisible()
  reported = true
  online = true
  await page.reload()
  await expect(visible('linux/amd64')).toBeVisible()
  await expect(visible('Online')).toBeVisible()
  await expect(visible('Enrolled · awaiting platform report')).toHaveCount(0)
  online = false
  await page.reload()
  await expect(visible('linux/amd64')).toBeVisible()
  await expect(visible('Offline')).toBeVisible()
  await expect(visible('Awaiting enrollment')).toHaveCount(0)
  await expect(visible('Enrolled · awaiting platform report')).toHaveCount(0)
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

for (const role of ['Admin', 'SuperAdmin']) {
  test(role + ' account controls protect peers and require confirmation for promotions', async ({ page }) => {
    const rows = ['Admin', 'SuperAdmin', 'User', 'User'].map((target, i) => ({
      id: uid.replace(/^1/, String(i + 2)), userName: 'Account' + i, role: target,
      email: i === 3 ? null : 'account' + i + '@example.test', emailConfirmed: i !== 3,
    }))
    await page.route('**/api/**', async route => {
      const path = new URL(route.request().url()).pathname.toLowerCase()
      if (path === '/api/admin/users') return route.fulfill({ json: { data: rows, total: rows.length, length: rows.length } })
      const result = fixture(path, route.request().method())
      if (path === '/api/account/profile') return route.fulfill({ json: { ...result.body, role } })
      await route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
    })
    await page.goto(server.origin + '/admin/users')
    const actions = i => page.locator('[data-user-actions="' + rows[i].id + '"]').filter({ visible: true })
    const edit = i => actions(i).getByRole('button', { name: 'Edit', exact: true })
    await expect(edit(1)).toBeDisabled()
    await expect(edit(0)).toBeEnabled({ enabled: role === 'SuperAdmin' })
    for (const i of [0, 1]) {
      const verification = page.getByRole('switch', { name: 'Change email verification for ' + rows[i].userName })
      await expect(verification).toBeChecked()
      await expect(verification).toBeDisabled()
    }
    const withoutEmail = actions(3).getByRole('button', { name: /More/ })
    await withoutEmail.press('Enter')
    await expect(page.getByRole('menuitem', { name: 'Send password setup link' })).toBeDisabled()
    await expect(page.getByRole('menuitem', { name: 'Reset password' })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menu')).toBeHidden()
    await expect(withoutEmail).toBeFocused()
    const more = actions(0).getByRole('button', { name: /More/ })
    await expect(more).toBeEnabled({ enabled: role === 'SuperAdmin' })
    await expect(actions(1).getByRole('button', { name: /More/ })).toBeDisabled()
    if (role === 'SuperAdmin') {
      await more.press('Enter')
      await expect(page.getByRole('menuitem', { name: 'Send password setup link' })).toBeEnabled()
      await expect(page.getByRole('menuitem', { name: /Reset password/i })).toHaveCount(0)
      await page.keyboard.press('Escape')
      await expect(page.getByRole('menu')).toBeHidden()
    }
    await edit(2).click()
    const dialog = page.getByRole('dialog')
    const promotion = dialog.getByRole('radio', { name: 'Super Admin' })
    await expect(promotion).toBeEnabled({ enabled: role === 'SuperAdmin' })
    if (role === 'SuperAdmin') {
      await dialog.getByText('Super Admin', { exact: true }).click()
      const save = dialog.getByRole('button', { name: /Save/ })
      await expect(save).toBeDisabled()
      await dialog.getByRole('checkbox', { name: /Account2/ }).press('Space')
      await expect(save).toBeEnabled()
    }
    await page.addScriptTag({ path: axePath })
    const violations = await dialog.evaluate(async element =>
      (await window.axe.run(element, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id))
    expect(violations).toEqual([])
    expect(await dialog.evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true)
  })
}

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
