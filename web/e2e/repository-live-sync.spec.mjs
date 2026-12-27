import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture } from '../../tests/visual/admin-operations-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

test('repository card explains how partial scans recover', async ({ page }) => {
  await page.route('**/api/**', async route => {
    const url = new URL(route.request().url())
    const { body, status } = fixture(url.pathname + url.search, route.request().method())
    if (url.pathname.toLowerCase() === '/api/admin/repobindings') {
      const rows = Array.isArray(body) ? body : body.data
      rows[0] = { ...rows[0], scanOutcome: 'LiveContent', lastScanMessage: 'Updated 3 challenges.' }
    }
    return route.fulfill({ status: status ?? 200, json: body ?? {} })
  })
  await page.goto(server.origin + '/admin/repo-bindings')
  const card = page.locator('[data-repo-binding]').first()
  await expect(card.getByRole('status').filter({ hasText: 'previous scan only synced content' })).toContainText('next scan will also check images and running instances')
  await expect(card).not.toContainText('blocked')
  await expect(card).toContainText('Updated 3 challenges.')
  expect(await card.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await page.addScriptTag({ path: createRequire(import.meta.url).resolve('axe-core/axe.min.js') })
  const violations = await page.evaluate(async () =>
    (await window.axe.run(document.querySelector('[data-repo-binding]'), { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id))
  expect(violations).toEqual([])
})
