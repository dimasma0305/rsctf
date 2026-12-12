import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture, guideSetup, posts } from '../../tests/visual/overview-pages-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
const rows = Array.from({ length: 300 }, (_, i) => ({
  ...posts[1], id: String(i + 1).padStart(8, '0'), title: `Update ${i + 1}`,
}))
let server
test.beforeAll(async () => { server = await serveAccountBuild(repositoryRoot + '/web/build') })
test.afterAll(async () => { await server?.close() })

test('news pagination supports numbered pages and compact keyboard jumps', async ({ page }) => {
  const writes = []
  await page.addInitScript({ content: guideSetup })
  await page.route('**/*', route => {
    const url = new URL(route.request().url())
    if (url.origin !== server.origin) return route.abort()
    if (!/^\/(api|hub)/.test(url.pathname)) return route.continue()
    const method = route.request().method()
    if (url.pathname.startsWith('/api/') && !['GET', 'HEAD'].includes(method)) writes.push(url.pathname)
    if (url.pathname === '/api/posts/page' && method === 'GET') {
      const skip = Number(url.searchParams.get('skip'))
      const count = Number(url.searchParams.get('count'))
      return route.fulfill({ json: { data: rows.slice(skip, skip + count), total: rows.length } })
    }
    const result = fixture(url.pathname + url.search, method, 'normal', 'User')
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + '/posts')
  const nav = page.getByRole('navigation', { name: 'News result pages' })
  const next = nav.getByRole('button', { name: 'Next page', exact: true })
  const previous = nav.getByRole('button', { name: 'Previous page', exact: true })
  const firstPost = page.locator('[data-post-card] h3').first()
  await expect(previous).toBeDisabled()
  await nav.scrollIntoViewIfNeeded()
  await page.addScriptTag({ path: axePath })
  const violations = await nav.evaluate(async el => {
    const wcag = await window.axe.run(el, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })
    const names = await window.axe.run(el, { runOnly: ['label-content-name-mismatch'] })
    return [...wcag.violations, ...names.violations].map(v => v.id)
  })
  expect(violations).toEqual([])

  if (page.viewportSize().width === 320) {
    const jump = nav.getByRole('button', { name: '1 / 30, Go to page', exact: true })
    const input = page.locator('input').and(page.getByLabel('Go to page', { exact: true }))
    await expect(jump).toContainText(/1\s*\/\s*30/)
    await expect(nav.getByRole('button', { name: 'Page 2', exact: true })).toBeHidden()
    for (const control of [previous, jump, next]) {
      const { width, height } = await control.boundingBox()
      expect(Math.min(width, height)).toBeGreaterThanOrEqual(44)
    }
    expect(await nav.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
    await jump.press('Enter')
    await expect(input).toBeFocused()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    const submit = page.getByRole('dialog').getByRole('button', { name: 'Go to page' })
    for (const invalid of ['0', '1.5', '31']) {
      await input.fill(invalid)
      await expect(submit).toBeDisabled()
      await input.press('Enter')
      await expect(input).toBeFocused()
    }
    expect(await page.evaluate(async () =>
      (await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map(v => v.id)
    )).toEqual([])
    await input.fill('8')
    await input.press('Escape')
    await expect(input).toBeHidden()
    await expect(jump).toBeFocused()
    await expect(firstPost).toHaveText('Update 1')
    await jump.press('Enter')
    await input.fill('27')
    await input.press('Enter')
    await expect(firstPost).toHaveText('Update 261')
    const current = nav.getByRole('button', { name: '27 / 30, Go to page', exact: true })
    await expect(current).toBeVisible()
    await current.press('Enter')
    await input.fill('1')
    await submit.click()
    await expect(input).toBeHidden()
    await expect(firstPost).toHaveText('Update 1')
    await expect(page.locator('#post-feed-title')).toBeFocused()
  } else {
    await next.click()
    await expect(firstPost).toHaveText('Update 11')
    await previous.click()
    await expect(firstPost).toHaveText('Update 1')
    const second = nav.getByRole('button', { name: 'Page 2', exact: true })
    await second.press('Enter')
    await expect(firstPost).toHaveText('Update 11')
    await expect(second).toHaveAttribute('aria-current', 'page')
  }
  expect(writes).toEqual([])
})
