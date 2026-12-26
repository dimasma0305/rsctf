import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { fixture } from '../../tests/visual/event-readiness-fixtures.mjs'
import { fixture as adminFixture } from '../../tests/visual/admin-operations-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

async function audit(page, area, info, label) {
  const position = () => area.evaluate(el => el.scrollIntoView({ block: 'center', behavior: 'instant' }))
  await position()
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await area.evaluate(async element => (await window.axe.run(element, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await page.screenshot({ path: info.outputPath(label + '.png') })
  if (info.project.name === 'compact') {
    await page.setViewportSize({ width: 390, height: 844 })
    await position()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
    await page.screenshot({ path: info.outputPath(label + '-390.png') })
    await page.setViewportSize({ width: 320, height: 568 })
  }
}

test('disabled VPN hides BYOC downloads while retaining history and reporting', async ({ page }, info) => {
  const game = createCompetitionFixture()
  game.config.adVpnEnabled = false
  game.challenges[0].type = 'AttackDefense'
  game.game.challenges = Object.groupBy(game.challenges, challenge => challenge.category)
  await page.addInitScript(userId => {
    localStorage.setItem('rsctf-player-guide:' + userId, JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] }))
  }, game.profile.userId)
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: true })
  const tokenMutations = []
  const downloads = []
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (/\/byoc\/(setup|compose)|\/vpn\/config/.test(path)) downloads.push(path)
    if (path === '/api/game/901/ad/token' && url.searchParams.get('personal') === 'true') {
      const meta = { participationId: 7, teamId: 7, canManage: true }
      if (request.method() === 'POST') {
        const { operationId, expectedRevision } = request.postDataJSON()
        tokenMutations.push(expectedRevision)
        return route.fulfill({ json: { ...meta, token: 'personal-fixture', revision: 5, operationId } })
      }
      return route.fulfill({ json: { ...meta, exists: true, revision: tokenMutations.length ? 5 : 4, hint: 'personal hint' } })
    }
    if (path === '/api/game/901/ad/token') return route.fulfill({ json: {
      exists: false, canManage: true, revision: 1, participationId: 7, teamId: 7,
    } })
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001, selfHosted: true,
        deliveryState: 'ByocConnecting', containerIp: '', containerPort: 0 }],
    } })
    const result = game.fixture(url.pathname + url.search, request.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  const notice = page.getByText(/WireGuard and BYOC setup are unavailable/).first()
  await expect(notice).toBeVisible()
  await expect(page.getByRole('button', { name: /Download setup script|Bring your own service/ })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Source history' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Report challenge' })).toBeVisible()
  await audit(page, notice.locator('xpath=ancestor::*[@role="status"][1]'), info, 'byoc')
  await page.goto(server.origin + '/games/901/challenges')
  await page.getByRole('button', { name: 'A&D Toolkit', exact: true }).press('Enter')
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByText(/WireGuard and BYOC setup are unavailable/)).toBeVisible()
  await expect(dialog.getByRole('link', { name: 'Download .conf' })).toHaveCount(0)
  await expect(dialog.getByRole('button', { name: 'Generate token' })).toBeVisible()
  const personal = dialog.getByLabel('Personal submission token', { exact: true })
  await personal.press('Space')
  await expect(dialog.getByText('personal hint')).toBeVisible()
  const rotate = dialog.getByRole('button', { name: 'Rotate token' })
  await rotate.press('Enter')
  const reveal = page.getByRole('dialog', { name: 'Personal submission token' })
  await expect(reveal.getByText('personal-fixture')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(rotate).toBeFocused()
  await personal.press('Space')
  await expect(dialog.getByRole('button', { name: 'Generate token' })).toBeVisible()
  await expect(dialog.getByText('personal hint')).toHaveCount(0)
  expect(tokenMutations).toEqual([4])
  expect(downloads).toEqual([])
})

test('readiness identifies the affected hill and VPN setting before launch', async ({ page }, info) => {
  let enabled = false
  await page.route('**/api/**', async route => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    const result = fixture(path, req.method())
    if (path === '/api/config') result.body = { ...result.body, adVpnEnabled: enabled }
    if (path === '/api/edit/games/19/challenges' && !enabled) {
      result.body[1].runtimeBlock = 'DockerEgressUnsupported'
      result.body[1].buildStatus = 'Success'
    }
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/readiness')
  const egress = page.locator('[data-readiness-check="egress"]')
  const vpn = page.locator('[data-readiness-check="vpn"]')
  await expect(egress).toContainText('allowEgress=true')
  await expect(egress).toContainText('#75 Prebuilt hill')
  await expect(vpn).toContainText('RSCTF_AD_VPN_ENABLED')
  await audit(page, egress, info, 'readiness')
  await audit(page, vpn, info, 'vpn')
  enabled = true
  await page.locator('[data-readiness-refresh]').press('Enter')
  await expect(egress).toHaveCount(0)
  await expect(vpn).toHaveCount(0)
})

test('inbox explains the configuration conflict and links to the exact challenge', async ({ page }, info) => {
  const id = '018f47d2-0c9a-4b31-8d1f-a1976639466f'
  const seen = Date.now()
  const release = '0.1.213'
  await page.route('**/api/**', async route => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    if (path === '/api/admin/errors') return route.fulfill({ json: [{
      id, source: 'Configuration', code: 'DockerEgressUnsupported', route: '',
      location: 'Game #19 · Challenge #75', status: 'New', firstSeen: seen, lastSeen: seen,
      firstRelease: release, lastRelease: release, occurrences: 1, affectedSessions: 0,
    }] })
    if (path === '/api/admin/errors/' + id) return route.fulfill({ json: {
      occurrences: [{ id, seen, release, gitSha: 'unknown', context: { gameId: 19, challengeId: 75 } }],
      feedback: [], trend: [],
    } })
    const result = adminFixture(path, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? {} })
  })
  await page.goto(server.origin + '/admin/errors')
  await expect(page.getByText(/Docker blocks allowEgress=true/)).toBeVisible()
  await page.getByRole('button', { name: 'View issue' }).press('Enter')
  const dialog = page.getByRole('dialog', { name: /Docker blocks allowEgress=true/ })
  await expect(dialog.getByRole('link', { name: /Open challenge #75/ })).toHaveAttribute('href', '/admin/games/19/challenges/75')
  const title = await dialog.getByRole('heading', { name: /Docker blocks/ }).boundingBox()
  const close = await dialog.getByRole('button', { name: 'Close', exact: true }).boundingBox()
  expect(title.x + title.width + 4).toBeLessThanOrEqual(close.x)
  await audit(page, dialog, info, 'inbox')
})
