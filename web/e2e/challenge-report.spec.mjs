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
async function player(page, game = createCompetitionFixture()) {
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
    const result = game.fixture(url.href, request.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  return writes
}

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
