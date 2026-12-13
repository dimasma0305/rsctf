import { expect, test } from '@playwright/test'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture as operations } from '../../tests/visual/admin-operations-fixtures.mjs'
import { fixture as overview, guideSetup, posts } from '../../tests/visual/overview-pages-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
const nextReference = 'ERR-182aee6a-ac11-4010-aa11-af264b601121'
let server
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

async function visit(page, path, interceptRead) {
  const writes = []
  await page.addInitScript({ content: guideSetup })
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    const { pathname } = url
    const method = request.method()
    if (!/^\/(api\/|hub)/.test(pathname)) return route.continue()
    if (pathname.startsWith('/api/') && !['GET', 'HEAD'].includes(method)) {
      writes.push(request)
      if (method === 'POST' && pathname === '/api/errors/report') {
        const id = writes.length === 1 ? reference : nextReference
        return route.fulfill({ status: 202, json: { accepted: true, reference: id } })
      }
      if (method === 'POST' && pathname === '/api/errors/feedback') return route.fulfill({ status: 204 })
      return route.fulfill({ status: 405 })
    }
    if (interceptRead && await interceptRead(pathname)) return route.fulfill({ status: 400, json: {} })
    if (pathname === '/api/posts/page') return route.fulfill({ json: { data: posts, total: posts.length } })
    const result = path !== '/admin/builds'
      ? overview(pathname + url.search, method, 'normal', 'User')
      : operations(pathname + url.search, method)
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + path)
  return writes
}

test('automatic receipt copies its reference and keeps optional details on the same report', async ({ page }) => {
  const writes = await visit(page, '/posts')
  await expect(page.locator('[data-post-card]').first()).toBeVisible()
  await page.evaluate(() => {
    navigator.clipboard.writeText = async text => { window.copiedReference = text }
    window.dispatchEvent(new ErrorEvent('error', { error: new Error('Local fixture') }))
  })
  const notice = page.locator('.mantine-Notification-root').filter({ hasText: 'This error was automatically reported' })
  await expect(notice).toContainText(reference)
  expect(writes).toHaveLength(1)
  expect(writes[0].postDataJSON()).toMatchObject({ code: 'RuntimeScriptFailure', assetKind: 'script' })
  const dismiss = notice.getByRole('button', { name: 'Dismiss error report notice' })
  if (page.viewportSize().width === 320) {
    // Mantine animates the notification into place. A transformed bounding
    // box can transiently be a fraction of a pixel short of the final size.
    await expect.poll(async () => {
      const box = await dismiss.boundingBox()
      return box ? Math.min(box.width, box.height) : 0
    }).toBeGreaterThanOrEqual(44)
    await expect.poll(() => notice.evaluate(el =>
      el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight + 1
    )).toBe(true)
  }
  await notice.getByRole('button', { name: 'Copy reference', exact: true }).click()
  await expect.poll(() => page.evaluate(() => window.copiedReference)).toBe(reference)

  const trigger = page.getByRole('button', { name: 'Add more details', exact: true })
  const dialog = page.getByRole('dialog', { name: 'Add more details' })
  const trying = dialog.getByLabel('What were you trying to do?')
  await expect(trigger).toHaveCount(1)
  await trigger.press('Enter')
  await expect(trying).toBeFocused()
  await expect.poll(() => notice.evaluate(el => {
    const box = el.getBoundingClientRect()
    return el.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2))
  })).toBe(false)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(trigger).toBeFocused()
  await trigger.press('Enter')
  await expect(trying).toBeFocused()
  await expect(dialog).toContainText(reference)
  expect(writes).toHaveLength(1)
  await trying.fill('Reading news')
  await dialog.getByLabel('What did you expect?').fill('The latest posts')
  await dialog.getByRole('button', { name: 'Send details' }).click()
  await expect(dialog.getByText(/Details added/)).toBeVisible()
  await dialog.getByRole('button', { name: 'Close' }).filter({ hasText: 'Close' }).click()
  await expect(dialog).toBeHidden()
  await dismiss.click()
  await expect(notice).toBeHidden()
  expect(writes.map(request => new URL(request.url()).pathname)).toEqual(['/api/errors/report', '/api/errors/feedback'])
  expect(writes[1].postDataJSON()).toEqual({
    reference: reference.slice(4), trying: 'Reading news', expected: 'The latest posts', contact: false,
  })
})

test('another error cannot discard the draft or change its reference', async ({ page }) => {
  const writes = await visit(page, '/posts')
  await expect(page.locator('[data-post-card]').first()).toBeVisible()
  const report = () => page.evaluate(() => window.dispatchEvent(new ErrorEvent('error', { error: new Error() })))
  await report()
  await page.getByRole('button', { name: 'Add more details' }).click()
  const dialog = page.getByRole('dialog', { name: 'Add more details' })
  const field = dialog.getByLabel('What were you trying to do?')
  await field.fill('Reading news')
  const response = page.waitForResponse('**/api/errors/report')
  await report()
  await response
  await expect(dialog).toContainText(reference)
  await expect(field).toHaveValue('Reading news')
  await dialog.getByRole('button', { name: 'Send details' }).click()
  await expect(dialog.getByText(/Details added/)).toBeFocused()
  expect(writes).toHaveLength(3)
  expect(writes[2].postDataJSON().reference).toBe(reference.slice(4))
  await page.keyboard.press('Escape')
  await expect(page.locator('.mantine-Notification-root')).toContainText(nextReference)
  await expect(page.getByRole('button', { name: 'Add more details' })).toBeFocused()
})

for (const [path, endpoint, result] of [
  ['/posts', '/api/posts/page', '[data-post-card]'],
  ['/games', '/api/game', '[data-event-catalog] a[href^="/games/"]'],
]) {
  test(`${path} retries a failed read once and disables the control until recovery`, async ({ page }) => {
    let reads = 0
    const { promise, resolve } = Promise.withResolvers()
    const writes = await visit(page, path, async url => {
      if (url !== endpoint) return false
      if (++reads === 1) return true
      await promise
      return false
    })
    const retry = page.getByRole('button', { name: 'Retry', exact: true })
    try {
      await retry.press('Enter')
      await expect(retry).toBeDisabled()
      await expect(retry).toHaveAttribute('aria-busy', 'true')
    } finally {
      resolve()
    }
    await expect(page.locator(result).first()).toBeVisible()
    await expect(retry).toHaveCount(0)
    expect(reads).toBe(2)
    expect(writes).toHaveLength(0)
  })
}

test('Clear failed names the destructive action and focuses Cancel without changing builds', async ({ page }) => {
  const writes = await visit(page, '/admin/builds')
  const opener = page.getByRole('button', { name: 'Clear failed', exact: true })
  await expect(opener).toBeEnabled()
  await opener.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Clear failed' })
  await expect(dialog.getByRole('button', { name: 'Clear failed', exact: true })).toBeVisible()
  await expect(dialog.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(dialog).toBeHidden()
  await expect(opener).toBeFocused()
  expect(writes).toHaveLength(0)
})
