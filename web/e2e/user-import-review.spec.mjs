import { expect, test } from '@playwright/test'
import { createHash } from 'node:crypto'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture } from '../../tests/visual/admin-navigation-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

async function review(page, count, origin = server.origin) {
  await page.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.origin !== origin) return route.abort()
    if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) {
      if (origin === server.origin) return route.continue()
      return route.fulfill({ response: await route.fetch({ url: server.origin + url.pathname + url.search }) })
    }
    const result = fixture(url.href, route.request().method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(origin + '/admin/users')
  await page.getByRole('button', { name: 'Import', exact: true }).click()
  await page.getByRole('menuitem', { name: 'Import CSV' }).click()
  const dialog = page.getByRole('dialog')
  const rows = Array.from({ length: count }, (_, i) => `Test Player ${i},player${i}@example.test,Test Team`)
  await dialog.getByRole('textbox', { name: 'CSV data' }).fill(['Real Name,Email,Team Name', ...rows].join('\n'))
  await dialog.getByRole('button', { name: /Parse & Continue/ }).click()
  await dialog.getByRole('button', { name: /Edit & Review →/ }).click()
  const grid = dialog.getByRole('region', { name: 'Users to import' })
  await expect(grid.getByRole('table', { name: 'Users to import' })).toBeVisible()
  return { dialog, grid }
}

test.use({ launchOptions: {
  ...(process.env.CHROME_BIN ? { executablePath: process.env.CHROME_BIN } : {}),
  args: ['--no-proxy-server', '--host-resolver-rules=MAP rsctf.test 127.0.0.1'],
} })

for (const scheme of ['http', 'https']) {
  test('CSV import submits once with a stable SHA-256 signature on ' + scheme, async ({ page }) => {
    const origin = scheme + '://rsctf.test'
    const { dialog } = await review(page, 1, origin)
    expect(await page.evaluate(() => [isSecureContext, !!crypto.subtle, !!crypto.randomUUID]))
      .toEqual(Array(3).fill(scheme === 'https'))
    const writes = []
    await page.route(origin + '/api/admin/users/import', async route => {
      writes.push(route.request().postDataJSON())
      const { operationId, ...request } = writes.at(-1)
      const pending = await page.evaluate(() => JSON.parse(sessionStorage.getItem('rsctf:admin:user-import-operation')))
      expect(pending).toMatchObject({
        operationId,
        requestSignature: createHash('sha256').update(JSON.stringify(request)).digest('hex'),
      })
      await route.fulfill({ json: { total: 1, created: 1, updated: 0, skipped: 0, users: [] } })
    })
    await dialog.getByRole('button', { name: /Options →/ }).click()
    await dialog.getByText('No team assignment', { exact: true }).click()
    const autoConfirm = dialog.getByRole('switch', { name: /Auto-confirm email/ })
    await expect(autoConfirm).toBeChecked()
    await autoConfirm.click()
    await expect(autoConfirm).not.toBeChecked()
    await dialog.getByRole('button', { name: 'Import 1 Users' }).click()
    await expect(dialog.getByText(/Import complete/)).toBeVisible()
    expect(writes).toHaveLength(1)
    expect(writes[0]).toMatchObject({ emailConfirmed: false, teamMode: 'none', eventAssignments: [] })
    expect(writes[0].operationId).toMatch(/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/i)
    expect(writes[0].rows).toMatchObject([{ email: 'player0@example.test', teamName: 'Test Team' }])
  })
}

test('CSV review fits a single row and keeps inputs readable', async ({ page }, info) => {
  const { dialog, grid } = await review(page, 1)
  await expect(grid.getByRole('textbox')).toHaveCount(5)
  const padding = await grid.getByRole('textbox').evaluateAll(inputs =>
    inputs.map(input => parseFloat(getComputedStyle(input).paddingInlineStart)))
  expect(Math.min(...padding)).toBeGreaterThanOrEqual(8)
  expect(await grid.evaluate(el => el.clientHeight - el.querySelector('table').offsetHeight)).toBeLessThan(24)
  expect(await dialog.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
  expect(await grid.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
  await expect(dialog.getByRole('button', { name: 'Options →' })).toBeVisible()
  await dialog.screenshot({ path: info.outputPath('review.png'), animations: 'disabled' })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(issue => issue.id))).toEqual([])
  await dialog.getByRole('searchbox').fill('unmatched')
  await expect(grid.getByText('No rows match the filter.')).toBeVisible()
  await dialog.getByRole('button', { name: 'Add Row' }).press('Enter')
  await expect(grid.getByRole('textbox', { name: 'Email, row 2' })).toBeVisible()
  await expect(grid.getByText('Enter a valid email')).toBeVisible()
})

test('long CSV reviews scroll locally and recover when the last page empties', async ({ page }) => {
  const { dialog, grid } = await review(page, 51)
  expect(await grid.evaluate(el => el.scrollHeight > el.clientHeight)).toBe(true)
  await dialog.getByRole('button', { name: 'Next page' }).click()
  await expect(grid.getByRole('textbox', { name: 'Email, row 51' })).toBeVisible()
  await grid.getByRole('button', { name: /Delete row/ }).press('Enter')
  await expect(grid.getByRole('textbox', { name: 'Email, row 1', exact: true })).toBeVisible()
  await grid.getByRole('button', { name: 'Restore row' }).click()
  await expect(grid.getByRole('textbox', { name: 'Email, row 51' })).toHaveValue('player50@example.test')
})
