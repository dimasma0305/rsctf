import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { fixture as adminFixture } from '../../tests/visual/admin-operations-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

const reference = 'ERR-018f47d2-0c9a-4b31-8d1f-a1976639466f'
async function player(page, game = createCompetitionFixture(), detailReady) {
  game.config.defaultLifetime = 10
  await page.addInitScript(userId => {
    localStorage.setItem('rsctf-player-guide:' + userId, JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] }))
  }, game.profile.userId)
  game.challenges[0].type = 'StaticContainer'
  game.responses['/api/game/901/challenges/9001'].type = 'StaticContainer'
  const writes = []
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (request.method() === 'POST' && path.startsWith('/api/')) {
      writes.push({ path, body: request.postData() ? request.postDataJSON() : null })
      if (path === '/api/errors/challenge/901/9001') {
        return writes.length === 1
          ? route.fulfill({ status: 503, json: {} })
          : route.fulfill({ json: { accepted: true, reference } })
      }
      if (path === '/api/game/901/container/9001') {
        return route.fulfill({ status: 503, headers: {
          'x-rsctf-error-reported': '1', 'x-rsctf-request-id': reference,
          'x-rsctf-asset-unavailable': 'challenge-image',
        }, json: { title: 'Challenge image unavailable', reference, status: 503 } })
      }
    }
    if (detailReady && path === '/api/game/901/challenges/9001') await detailReady
    const result = game.fixture(url.href, request.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  return writes
}

test('challenge type and unsolved filters stay in their tab after reload', async ({ page, context }) => {
  const second = await context.newPage()
  for (const tab of [page, second]) {
    const game = createCompetitionFixture()
    game.challenges[2].type = 'AttackDefense'
    await player(tab, game)
    await tab.getByRole('button', { name: 'Close', exact: true }).click()
    await expect(tab.getByRole('button', { name: 'Report challenge' })).toHaveCount(0)
  }
  const unsolved = page.getByRole('switch', { name: 'Unsolved' })
  await unsolved.click()
  await page.getByRole('button', { name: /^Filters/ }).click()
  await page.getByRole('combobox', { name: 'Challenge type' }).click()
  await page.getByRole('option', { name: 'CTF', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Filters · 2' })).toBeVisible()
  await page.reload()
  await expect(unsolved).toBeChecked()
  await expect(page.getByRole('button', { name: 'Filters · 2' })).toBeVisible()
  await expect(second.getByRole('switch', { name: 'Unsolved' })).not.toBeChecked()
  await expect(second.getByRole('button', { name: 'Filters', exact: true })).toBeVisible()
  await second.close()
})

test('desktop challenge details follow the grid and scroll independently', async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 720 })
  const game = createCompetitionFixture()
  for (const id of [9070, 9090]) {
    game.responses[`/api/game/901/challenges/${id}`].content = 'Long challenge description.\n\n'.repeat(60)
  }
  await player(page, game)
  const panel = page.locator('[data-challenge-detail]')
  await panel.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(panel).toHaveCount(0)

  await page.getByRole('link', { name: /Challenge 070/ }).click()
  const heading = panel.locator('#competition-challenge-title')
  await expect(heading).toContainText('Challenge 070')
  const submit = panel.locator('form button[type="submit"]')
  await expect(submit).toBeVisible()
  await expect(panel).toBeInViewport({ ratio: 0.99 })
  expect(await page.evaluate(() => scrollY > innerHeight)).toBe(true)

  await page.evaluate(() => window.scrollBy(0, innerHeight))
  await expect(panel).toBeInViewport({ ratio: 0.99 })
  const gridPosition = await page.evaluate(() => scrollY)
  await panel.press('End')
  await expect(submit).toBeInViewport()
  expect(await panel.evaluate(el => el.scrollTop)).toBeGreaterThan(0)
  expect(await page.evaluate(() => scrollY)).toBe(gridPosition)

  await page.getByRole('link', { name: /Challenge 090/ }).click()
  await expect(heading).toContainText('Challenge 090')
  await expect(heading).toBeInViewport()
  await expect.poll(() => panel.evaluate(el => el.scrollTop)).toBe(0)
})

test('Back explains a filtered selection and Close restores focus to search', async ({ page }, info) => {
  await page.setViewportSize({ width: 1600, height: 1000 })
  await player(page)
  const search = page.getByRole('searchbox', { name: 'Find a challenge' })
  const hidden = page.getByText('Your filters hide this challenge from the list.')
  await expect(page.getByRole('button', { name: 'Report challenge' })).toBeVisible()
  await search.fill('Cookie Jar')
  await expect(hidden).toBeVisible()
  await page.getByRole('region', { name: 'Challenge list' }).getByRole('link', { name: /Cookie Jar/ }).click()
  await expect(hidden).toHaveCount(0)
  await page.goBack()
  await expect(hidden).toBeVisible()
  await expect(search).toHaveValue('Cookie Jar')
  await page.setViewportSize(info.project.use.viewport)
  await page.getByRole('button', { name: 'Clear filters to show in list' }).click()
  await expect(hidden).toHaveCount(0)
  await page.setViewportSize({ width: 1600, height: 1000 })
  await expect(search).toHaveValue('')
  await search.fill('nothing matches this')
  await expect(hidden).toBeVisible()
  await page.getByRole('button', { name: 'Close', exact: true }).press('Enter')
  await expect(search).toBeFocused()
  await page.getByRole('button', { name: 'Reset filters' }).press('Enter')
  await expect(search).toBeFocused()
})

test('resizing with Filters open keeps only the challenge dialog and restores list focus', async ({ page }, info) => {
  await page.setViewportSize({ width: 1600, height: 1000 })
  await player(page)
  await expect(page.getByRole('button', { name: 'Report challenge' })).toBeVisible()
  const search = page.getByRole('searchbox', { name: 'Find a challenge' })
  await search.fill('Ret2win')
  const filters = page.getByRole('button', { name: /^Filters/ })
  await filters.click()
  await expect(page.getByRole('combobox', { name: 'Category', exact: true })).toBeVisible()
  await page.setViewportSize(info.project.name === 'desktop' ? { width: 900, height: 800 } : info.project.use.viewport)
  const detail = page.getByRole('dialog').filter({ has: page.getByRole('button', { name: 'Report challenge' }) })
  await expect(detail).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(1)
  await expect.poll(() => detail.evaluate(el => el.contains(document.activeElement))).toBe(true)
  await detail.getByRole('button', { name: 'Close', exact: true }).press('Enter')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(search).toBeFocused()
  await expect(search).toHaveValue('Ret2win')
  await page.setViewportSize({ width: 1600, height: 1000 })
  await expect(filters).toHaveAttribute('aria-expanded', 'false')
  await expect(page.getByRole('dialog')).toHaveCount(0)
})

test('late challenge details keep focus inside Filters', async ({ page }) => {
  await page.setViewportSize({ width: 1600, height: 1000 })
  const detail = Promise.withResolvers()
  await player(page, createCompetitionFixture(), detail.promise)
  const filters = page.getByRole('button', { name: /^Filters/ })
  const category = page.getByRole('combobox', { name: 'Category', exact: true })
  try {
    await filters.press('Enter')
    await expect(category).toBeFocused()
  } finally {
    detail.resolve()
  }
  await expect(page.getByRole('button', { name: 'Report challenge' })).toBeVisible()
  await expect(category).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(filters).toBeFocused()
})

test('Reset filters inside the popup keeps keyboard focus across layout changes', async ({ page }, info) => {
  await player(page)
  await page.getByRole('button', { name: 'Close', exact: true }).click()
  const search = page.getByRole('searchbox', { name: 'Find a challenge' })
  await search.fill('Ret2win')
  const filters = page.getByRole('button', { name: /^Filters/ })
  await filters.press('Enter')
  const popup = page.getByRole('dialog', { name: /Filters/ })
  await popup.getByRole('button', { name: 'Reset filters' }).press('Enter')
  await expect(search).toHaveValue('')
  await expect(popup).toHaveCount(0)
  await expect(filters).toBeFocused()
  const desktop = { width: 1600, height: 1000 }
  const phone = { width: 390, height: 844 }
  const layouts = info.project.name === 'compact' ? [desktop, phone, desktop] : [phone, desktop, phone]
  for (const size of layouts) {
    await page.setViewportSize(size)
    await expect(page.getByRole('radiogroup', { name: 'Challenge view' })).toBeVisible({ visible: size === desktop })
    await expect(filters).toBeFocused()
    await expect(filters).toHaveAttribute('aria-expanded', 'false')
    await expect(popup).toHaveCount(0)
  }
  await page.keyboard.press('Enter')
  await expect(page.getByRole('combobox', { name: 'Category', exact: true })).toBeFocused()
  await expect(filters).toHaveAttribute('aria-expanded', 'true')
  await page.keyboard.press('Escape')
  await expect(popup).toHaveCount(0)
  await expect(filters).toBeFocused()
  await search.fill('Ret2win')
  await page.getByRole('button', { name: 'Reset filters' }).press('Enter')
  await expect(search).toBeFocused()
})

test('open Filters returns focus after changing layouts before Escape or Reset', async ({ page }, info) => {
  await player(page)
  await page.getByRole('button', { name: 'Close', exact: true }).click()
  const search = page.getByRole('searchbox', { name: 'Find a challenge' })
  const filters = page.getByRole('button', { name: /^Filters/ })
  const popup = page.getByRole('dialog', { name: /Filters/ })
  const category = popup.getByRole('combobox', { name: 'Category', exact: true })
  const phone = { width: 390, height: 844 }
  const desktop = { width: 1600, height: 1000 }
  const layouts = info.project.name === 'compact' ? [desktop, phone] : [phone, desktop]
  for (const size of layouts) {
    await search.fill('Ret2win')
    await filters.press('Enter')
    await expect(category).toBeFocused()
    await page.setViewportSize(size)
    await expect(popup).toHaveAccessibleName(size === phone ? 'Filters and view' : 'Filters')
    await expect(category).toBeFocused()
    if (size === layouts[0]) await page.keyboard.press('Escape')
    else await popup.getByRole('button', { name: 'Reset filters' }).press('Enter')
    await expect(popup).toHaveCount(0)
    await expect(filters).toBeFocused({ timeout: 2000 })
    await expect(search).toHaveValue(size === layouts[0] ? 'Ret2win' : '')
  }
})

async function rotateReport(page, text) {
  await page.setViewportSize({ width: 1600, height: 1000 })
  const writes = await player(page)
  const trigger = page.getByRole('button', { name: 'Report challenge' })
  await trigger.click()
  const dialog = page.getByRole('dialog', { name: 'Report challenge' })
  await expect(dialog.getByLabel('What went wrong?')).toBeFocused()
  const field = dialog.getByLabel('What did you expect?')
  await field.fill(text)
  await page.keyboard.press('Control+End')
  await page.setViewportSize({ width: 690, height: 320 })
  await expect(page.locator('[role="dialog"][inert]')).toHaveCount(1)
  await expect(field).toBeFocused()
  await expect(field).toHaveValue(text)
  return { field, dialog, trigger, writes }
}

test('rotated report keeps the active editor visible without another keystroke', async ({ page }, info) => {
  const text = info.project.name === 'compact' ? 'A readable field' : 'Phone landscape draft line. '.repeat(16)
  const { field } = await rotateReport(page, text)
  await expect.poll(() => field.evaluate(el => {
    const box = el.getBoundingClientRect()
    return [box.top + 4, box.bottom - 4].every(y => document.elementFromPoint(box.x + 12, y) === el)
  }), { timeout: 2500 }).toBe(true)
  expect(await field.evaluate(el => el.selectionStart)).toBe(text.length)
})

test('rotated report restores focus inside the replacement challenge on close', async ({ page }, info) => {
  const { dialog, trigger, writes } = await rotateReport(page, 'Keep this draft')
  await page.keyboard.press('x')
  if (info.project.name === 'compact') await dialog.getByRole('button', { name: 'Close' }).last().click()
  else await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(trigger).toBeFocused({ timeout: 2500 })
  await expect(trigger).toBeInViewport()
  await page.keyboard.press('Enter')
  await expect(dialog.getByLabel('What did you expect?')).toHaveValue('Keep this draftx')
  expect(writes).toEqual([])
})

test('report fields show independent counters and warn at the typing limit', async ({ page }) => {
  const writes = await player(page)
  await page.getByRole('button', { name: 'Report challenge' }).click()
  const dialog = page.getByRole('dialog', { name: 'Report challenge' })
  for (const label of ['What went wrong?', 'What did you expect?']) {
    const field = dialog.getByLabel(label)
    await field.fill('x'.repeat(499))
    await expect(field).toHaveAccessibleDescription('499 / 500')
    await field.press('x')
    await field.press('y')
    await expect(field).toHaveValue('x'.repeat(500))
    await expect(field).toHaveAccessibleDescription(/500 \/ 500.*Limit reached/)
    await field.fill('')
    await expect(field).toHaveAccessibleDescription('0 / 500')
  }
  expect(writes).toEqual([])
})

test('report an unsolved challenge, retry safely and restore focus', async ({ page }, info) => {
  const writes = await player(page)
  const trigger = page.getByRole('button', { name: 'Report challenge' })
  await expect(trigger).toBeVisible()
  await trigger.scrollIntoViewIfNeeded()
  await trigger.focus()
  await expect.poll(() => trigger.evaluate(el => {
    const box = el.getBoundingClientRect()
    return [box.top + 2, box.bottom - 2].every(y => el.contains(document.elementFromPoint(box.x + box.width / 2, y)))
  })).toBe(true)
  await page.screenshot({ path: info.outputPath('challenge.png') })
  await page.keyboard.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Report challenge' })
  const problem = dialog.getByLabel('What went wrong?')
  await expect(problem).toBeFocused()
  await expect(dialog.getByText('Ret2win')).toBeVisible()
  const send = dialog.getByRole('button', { name: 'Send report' })
  await expect(send).toBeDisabled()
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(issue => issue.id))).toEqual([])
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth && document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.screenshot({ path: info.outputPath('report.png') })
  for (let i = 0; i < 7; i++) {
    await page.keyboard.press('Tab')
    expect(await dialog.evaluate(el => el.contains(document.activeElement))).toBe(true)
  }
  await page.keyboard.press('Escape')
  await expect(trigger).toBeFocused()
  expect(writes).toHaveLength(0)
  await trigger.click()
  await problem.fill('Attachment missing https://example.invalid')
  await dialog.getByLabel('What did you expect?').fill('A ZIP file')
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(problem).toHaveValue('Attachment missing https://example.invalid')
  await page.setViewportSize({ width: 844, height: 390 })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByLabel('What did you expect?')).toHaveValue('A ZIP file')
  await page.setViewportSize(info.project.use.viewport)
  await page.keyboard.press('Escape')
  await expect(trigger).toBeFocused()
  await page.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(trigger).toHaveCount(0)
  await page.getByLabel('Find a challenge', { exact: true }).fill('Ret2win')
  await page.getByRole('region', { name: 'Challenge list' }).getByRole('link', { name: /Ret2win/ }).click()
  await trigger.click()
  await expect(problem).toHaveValue('Attachment missing https://example.invalid')
  await expect(dialog.getByLabel('What did you expect?')).toHaveValue('A ZIP file')
  expect(writes).toHaveLength(0)
  await send.click()
  await expect(dialog.getByText(/Could not send/)).toBeVisible()
  await send.click()
  await expect(dialog.getByRole('status')).toContainText(reference)
  expect(writes).toHaveLength(2)
  expect(writes[0]).toEqual(writes[1])
  expect(writes[0]).toEqual({ path: '/api/errors/challenge/901/9001', body: {
    trying: 'Attachment missing [redacted]', expected: 'A ZIP file', contact: false, operationId: expect.any(String),
  } })
  await expect(send).toHaveCount(0)
  await page.keyboard.press('Escape')
  await expect(trigger).toBeFocused()
  await trigger.click()
  await expect(problem).toHaveValue('')
})

test('challenge report survives refresh, reuses its retry ID and clears on success', async ({ page }) => {
  const writes = await player(page)
  const open = page.getByRole('button', { name: 'Report challenge' })
  const dialog = page.getByRole('dialog', { name: 'Report challenge' })
  const problem = dialog.getByLabel('What went wrong?')
  const expected = dialog.getByLabel('What did you expect?')
  const send = dialog.getByRole('button', { name: 'Send report' })
  await open.click()
  await problem.fill('Attachment missing')
  await expected.fill('A downloadable file')
  await page.reload()
  await open.click()
  await expect(problem).toHaveValue('Attachment missing')
  await expect(expected).toHaveValue('A downloadable file')
  expect(writes).toHaveLength(0)
  await send.click()
  await expect(dialog.getByText(/Could not send/)).toBeVisible()
  await page.reload()
  await open.click()
  await send.click()
  await expect(dialog.getByRole('status')).toContainText(reference)
  expect(writes[1]).toEqual(writes[0])
  await page.reload()
  await open.click()
  await expect(problem).toHaveValue('')
  await expect(expected).toHaveValue('')
})

test('report drafts do not follow a player to a different team', async ({ page }) => {
  const game = createCompetitionFixture()
  await player(page, game)
  const open = page.getByRole('button', { name: 'Report challenge' })
  await open.click()
  const problem = page.getByLabel('What went wrong?')
  await problem.fill('Private draft')
  game.responses['/api/game/901/details'].rank.id++
  await page.reload()
  await open.click()
  await expect(problem).toHaveValue('')
})

test('unavailable build shows the automatic receipt without a second browser report', async ({ page }) => {
  const writes = await player(page)
  const create = page.getByRole('button', { name: 'Create', exact: true })
  await expect(create).toBeVisible()
  expect(await create.locator('.mantine-Button-label').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await create.click()
  await expect(page.getByText(/This error was automatically reported/)).toContainText(reference)
  await expect(page.getByRole('button', { name: 'Add more details' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Create', exact: true })).toBeEnabled()
  expect(writes.map(write => write.path)).toEqual(['/api/game/901/container/9001'])
})

test('administrators see the player report, matching reference and challenge link', async ({ page }, info) => {
  const id = reference.slice(4)
  const seen = Date.now()
  const release = '0.1.213'
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path === '/api/admin/errors') return route.fulfill({ json: [{
      id, code: 'ChallengeReport', source: 'Player', route: '/games/{id}/challenges',
      location: 'Game #901 · Challenge #9001', status: 'New', firstSeen: seen, lastSeen: seen,
      firstRelease: release, lastRelease: release, occurrences: 1, affectedSessions: 1,
    }] })
    if (path === '/api/admin/errors/' + id) return route.fulfill({ json: {
      occurrences: [{ id, seen, release, gitSha: 'unknown', context: { gameId: 901, challengeId: 9001 } }],
      feedback: [{ reference: id, seen, trying: 'The attachment is missing.', expected: 'A ZIP file', contactUser: null }],
      trend: [{ hour: Math.floor(seen / 3600000) * 3600000, count: 1 }],
    } })
    const result = adminFixture(path, request.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + '/admin/errors')
  await expect(page.getByText('Game #901 · Challenge #9001', { exact: true })).toBeVisible()
  const lookup = page.waitForRequest(request =>
    new URL(request.url()).searchParams.get('reference') === id
  )
  await page.getByRole('searchbox', { name: 'Find an issue' }).fill(reference)
  await lookup
  await page.getByRole('button', { name: 'View issue' }).click()
  const dialog = page.getByRole('dialog', { name: 'Player challenge report' })
  await expect(dialog.getByRole('link', { name: 'Open challenge #9001' })).toHaveAttribute('href', '/admin/games/901/challenges/9001')
  await expect(dialog.getByText('The attachment is missing.')).toBeVisible()
  await expect(dialog.getByText('No permission to contact')).toBeVisible()
  await expect(dialog.getByText(reference, { exact: true }).last()).toBeVisible()
  await dialog.getByText('The attachment is missing.').scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('admin.png') })
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
})
