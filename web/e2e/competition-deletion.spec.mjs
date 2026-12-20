import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture } from '../../tests/visual/admin-navigation-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
const title = 'Finals · QA'
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

async function settings(page, { role = 'SuperAdmin', enabled = true, state = 'live' } = {}) {
  const writes = []
  const game = {
    ...fixture('/api/edit/games/19').body, title, hidden: false, configurationRevision: 5,
    start: Date.now() + (state === 'scheduled' ? 3600000 : -3600000),
    end: Date.now() + (state === 'finished' ? -1000 : 7200000),
  }
  await page.route('**/api/**', async route => {
    const { pathname } = new URL(route.request().url())
    const method = route.request().method()
    if (method === 'POST' && pathname === '/api/edit/games/19/purge') {
      writes.push(route.request().postDataJSON())
      return route.fulfill({ json: game })
    }
    if (method === 'DELETE') writes.push(pathname)
    const result = fixture(pathname, method)
    if (pathname === '/api/config') return route.fulfill({ json: { ...result.body, allowCompetitionHistoryPurge: enabled } })
    if (pathname === '/api/account/profile') return route.fulfill({ json: { ...result.body, role } })
    if (pathname === '/api/edit/games/19') return route.fulfill({ json: game })
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + '/admin/games/19/info')
  const actions = page.getByRole('button', { name: 'Event actions' })
  await expect(actions).toBeEnabled()
  await actions.press('Enter')
  await expect(actions).toHaveAttribute('aria-expanded', 'true')
  return writes
}

for (const [state, scheme] of [['live', 'dark'], ['live', 'light'], ['finished', 'dark'], ['scheduled', 'dark']]) {
  test('Super Admin confirms the saved title for a ' + state + ' competition in ' + scheme, async ({ page }) => {
    await page.addInitScript(value => localStorage.setItem('mantine-color-scheme-value', value), scheme)
    const writes = await settings(page, { state })
    const action = page.getByRole('menuitem', { name: 'Delete competition' })
    await action.press('Enter')
    const dialog = page.getByRole('dialog', { name: 'Delete competition permanently?' })
    const confirm = dialog.getByRole('button', { name: 'Permanently delete' })
    const input = dialog.getByRole('textbox')
    await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused()
    await expect(confirm).toBeDisabled()
    await input.fill(title + ' ')
    await expect(confirm).toBeDisabled()
    await input.fill(title)
    await expect(confirm).toBeEnabled()
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(dialog).toBeHidden()
    expect(writes).toEqual([])
    await page.getByRole('button', { name: 'Event actions' }).click()
    await action.click()
    await expect(input).toHaveValue('')
    await input.fill(title)
    if (state === 'live') {
      await confirm.hover()
      await page.addScriptTag({ path: axePath })
      const violations = await page.evaluate(async () =>
        (await window.axe.run('[role="dialog"]', { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] }))
          .violations.flatMap(v => v.nodes.map(n => [v.id, n.html, n.failureSummary])))
      expect(violations).toEqual([])
      expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth)).toBe(true)
      await page.screenshot({ path: test.info().outputPath('delete-confirmation.png'), fullPage: true })
    }
    await confirm.press('Enter')
    await expect(page).toHaveURL(server.origin + '/admin/games')
    expect(writes).toEqual([{ confirmationTitle: title, expectedConfigurationRevision: 5, operationId: expect.stringMatching(/^[a-f0-9-]{36}$/i) }])
  })
}

for (const [role, enabled, reason] of [
  ['Admin', true, /Only a Super Admin/],
  ['SuperAdmin', false, /disabled on this server/],
]) {
  test(role + ' cannot delete a running competition with purge enabled=' + enabled, async ({ page }) => {
    const writes = await settings(page, { role, enabled })
    await expect(page.getByText(reason)).toBeVisible()
    await expect(page.getByRole('menuitem', { name: /delete/i })).toHaveCount(0)
    expect(writes).toEqual([])
  })
}

test('Admin keeps the guarded ordinary deletion for a scheduled competition', async ({ page }) => {
  const writes = await settings(page, { role: 'Admin', state: 'scheduled' })
  await page.getByRole('menuitem', { name: 'Delete competition' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText(title)
  await dialog.getByRole('button', { name: /delete/i }).click()
  await expect.poll(() => writes).toEqual(['/api/edit/games/19'])
})
