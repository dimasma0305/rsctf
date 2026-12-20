import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

async function openWriteup(page, origin) {
  await page.goto(origin + '/games/901/challenges')
  const filters = page.locator('[data-challenge-filters]')
  await expect(filters).toBeVisible()
  const open = page.getByRole('button', { name: 'Submit Writeup', exact: true })
  if (!await open.isVisible()) await filters.press('Enter')
  await open.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Writeup Management' })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByRole('banner')).toHaveCount(0)
  return dialog
}

for (const scheme of ['http', 'https']) {
  test('writeup checks status and retries the same PDF after a lost reply on ' + scheme, async ({ page, browser }) => {
    const origin = scheme + '://rsctf.test'
    const game = createCompetitionFixture()
    game.game.writeupRequired = true
    Object.assign(game.responses['/api/game/901/details'], {
      writeupRequired: true, writeupDeadline: Date.now() + 3600000,
    })
    const writes = []
    let reads = 0
    const pdf = { name: 'team-report.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.7\n%%EOF') }
    const storedName = () => `Writeup-901-11-${writes[0]}.pdf`
    const serveFixture = async client => {
      await client.addInitScript(userId => {
        localStorage.setItem('rsctf-player-guide:' + userId, JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] }))
      }, game.profile.userId)
      await client.route('**/*', async route => {
        const request = route.request()
        const url = new URL(request.url())
        if (url.origin !== origin) return route.abort()
        if (url.pathname === '/api/game/901/writeup') {
          if (request.method() === 'POST') {
            writes.push(request.headers()['x-rsctf-operation-id'])
            expect(request.postDataBuffer().includes(pdf.buffer)).toBe(true)
            if (writes.length === 1) return route.abort('connectionreset')
            return route.fulfill({ status: 200, body: '' })
          }
          reads++
          return route.fulfill({ json: writes.length
            ? { submitted: true, name: storedName(), fileSize: pdf.buffer.length }
            : { submitted: false } })
        }
        if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/hub')) {
          const result = game.fixture(url.href, request.method())
          return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
        }
        return route.fulfill({ response: await route.fetch({ url: server.origin + url.pathname + url.search }) })
      })
    }
    await serveFixture(page)
    const dialog = await openWriteup(page, origin)
    expect(await page.evaluate(() => isSecureContext)).toBe(scheme === 'https')
    await dialog.locator('input[type=file]').setInputFiles(pdf)
    const submit = dialog.getByRole('button', { name: 'Submit Writeup', exact: true })
    const retry = dialog.getByRole('button', { name: 'Retry upload', exact: true })
    const status = dialog.getByRole('button', { name: 'Check submission status' })
    await expect(submit).toBeEnabled()
    if (scheme === 'http') {
      // Fail only the synchronous preparation step in the disposable page.
      // Restore the native API before any other browser task can run.
      await submit.evaluate(button => {
        const original = Object.getOwnPropertyDescriptor(crypto, 'getRandomValues')
        try {
          Object.defineProperty(crypto, 'getRandomValues', {
            configurable: true,
            value() { throw new Error('Random source unavailable') },
          })
          button.click()
        } finally {
          if (original) Object.defineProperty(crypto, 'getRandomValues', original)
          else delete crypto.getRandomValues
        }
      })
      await expect(dialog.getByText('Could not prepare upload', { exact: true })).toBeVisible()
      await expect(dialog.getByText(/Nothing was sent/)).toBeVisible()
      await expect(dialog.getByText(pdf.name, { exact: true }).first()).toBeVisible()
      await expect(status).toHaveCount(0)
      expect(writes).toHaveLength(0)
      expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
      await retry.press('Enter')
    } else {
      await submit.press('Enter')
    }
    await expect(status).toBeVisible()
    await expect(dialog.getByText(/Nothing was sent/)).toHaveCount(0)
    await expect(dialog.getByText('Upload not confirmed', { exact: true })).toBeVisible()
    const before = reads
    await status.press('Enter')
    await expect.poll(() => reads).toBeGreaterThan(before)
    await expect(dialog.getByText(storedName(), { exact: true })).toBeVisible()
    await expect(dialog.getByText(pdf.name, { exact: true }).first()).toBeVisible()
    expect(writes).toHaveLength(1)
    expect(writes[0]).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i)
    expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
    await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
    expect(await page.evaluate(async () => (await window.axe.run({
      runOnly: { type: 'rule', values: ['landmark-no-duplicate-banner', 'aria-dialog-name'] },
    })).violations.map(v => v.id))).toEqual([])
    await retry.press('Enter')
    await expect(dialog.getByText(/Your writeup has been saved/)).toBeVisible()
    expect(writes).toEqual([writes[0], writes[0]])
    await page.keyboard.press('Escape')
    await expect(dialog).toBeHidden()
    // A separate browser context cannot reuse the first dialog's local acknowledgement or SWR cache.
    const fresh = await browser.newPage({ viewport: page.viewportSize(), locale: 'en-US', serviceWorkers: 'block' })
    try {
      await serveFixture(fresh)
      const beforeReadback = reads
      const reopened = await openWriteup(fresh, origin)
      await expect(reopened.getByText(storedName(), { exact: true })).toBeVisible()
      await expect(reopened.getByRole('button', { name: 'Submit Writeup' })).toBeDisabled()
      expect(reads).toBeGreaterThan(beforeReadback)
      expect(writes).toHaveLength(2)
    } finally {
      await fresh.close()
    }
  })
}
