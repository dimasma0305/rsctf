// Read-only fixtures: no production API, VPN profile, or service is accessed.
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { chromium, expect } from '../../web/node_modules/@playwright/test/index.mjs'
import { serveAccountBuild } from './account-access-fixtures.mjs'
import { createCompetitionFixture } from './competition-fixtures.mjs'
import { fixture as fallback } from './full-layout-fixtures.mjs'
import { resolveChromium } from './cdp.mjs'
import { repositoryRoot } from './route-catalog.mjs'

const baseline = process.argv.includes('--baseline')
const output = resolve(process.env.RSCTF_CONNECTION_OUTPUT || `${repositoryRoot}/visual-audit-output/connection-tools`)
mkdirSync(output, { recursive: true })
const server = await serveAccountBuild(resolve(process.env.RSCTF_CONNECTION_BUILD || `${repositoryRoot}/web/build`))
const browser = await chromium.launch({ executablePath: resolveChromium(), args: ['--no-sandbox'] })
const report = []
try {
  for (const width of [1440, 390, 320]) {
    for (const scenario of [
      { name: 'hosted-ad', type: 'AttackDefense', proof: false, notice: true },
      { name: 'hosted-koth', type: 'KingOfTheHill', proof: false, notice: true },
      { name: 'ordinary', type: 'StaticAttachment', proof: false, notice: false },
      { name: 'proof-required', type: 'StaticAttachment', proof: true, notice: true },
    ]) {
      const page = await browser.newPage({ viewport: { width, height: width === 320 ? 568 : 844 }, reducedMotion: 'reduce' })
      const data = createCompetitionFixture(), errors = [], requests = []
      page.on('pageerror', error => errors.push(error.message))
      data.config.portMapping = 'PlatformProxy'
      data.game.vpnAccessRequired = scenario.proof
      data.challenges[0].type = scenario.type
      data.game.challenges = Object.groupBy(data.challenges, challenge => challenge.category)
      data.responses['/api/game/901/ad/state'] = {
        currentRound: 7, startRound: 1, epochTicks: 8, roundEndsAt: Date.now() + 60000,
        flagsReady: true, flagDeliveryFailures: 0, scoringPaused: false,
        services: [{ adTeamServiceId: 91, challengeId: 9001, selfHosted: false,
          deliveryState: 'Managed', zipPatchEnabled: true, canReset: false }],
      }
      data.responses['/api/game/901/ad/token'] = {
        exists: false, canManage: true, revision: 1, participationId: 7, teamId: 7,
      }
      await page.addInitScript(userId => {
        localStorage.setItem('rsctf-player-guide:' + userId, JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] }))
      }, data.profile.userId)
      await page.route('**/*', async route => {
        const request = route.request(), url = new URL(request.url())
        if (url.origin !== server.origin) return route.abort()
        if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
        requests.push(url.pathname.toLowerCase())
        let result = data.fixture(url.href, request.method())
        if (result.status === 404) result = fallback(url.pathname + url.search, request.method(), 'User')
        return route.fulfill({ status: result.status || 200, json: result.body })
      })
      await page.goto(`${server.origin}/games/901/challenges`)
      await expect(page.getByRole('navigation', { name: 'Game sections' })).toBeVisible()
      await expect(page.getByRole('button', { name: 'Filters', exact: true })).toBeVisible()
      const stateReadsBeforeOpen = requests.filter(path => path === '/api/game/901/ad/state').length
      const trigger = page.getByRole('button', { name: width >= 800 ? 'Connection tools' : 'Open menu', exact: true })
      await trigger.focus()
      await page.keyboard.press('Enter')
      const panel = width >= 800
        ? page.getByRole('dialog', { name: 'Connection tools', exact: true })
        : page.locator('.mantine-Drawer-body')
      await expect(panel).toBeVisible()
      await expect(panel.getByRole('button', { name: 'WSRX Settings', exact: true })).toBeVisible()
      const notice = panel.getByText(/This event requires WireGuard/)
      const download = panel.getByRole('link', { name: 'Download .conf', exact: true })
      if (scenario.notice && !baseline) {
        await expect(notice).toBeVisible()
        await expect(panel.getByText(/A&D Toolkit/)).toBeVisible()
        await expect(download).toHaveAttribute('href', '/api/game/901/vpn/config')
        await download.focus()
        await expect(download).toBeFocused()
      } else if (!scenario.notice) {
        await expect(notice).toHaveCount(0)
        await expect(download).toHaveCount(0)
      }
      await panel.getByRole('button', { name: 'WSRX Settings', exact: true }).click()
      await expect(panel.getByRole('textbox')).toBeVisible()
      await panel.getByRole('button', { name: 'WSRX Settings', exact: true }).click()
      if (scenario.notice && !baseline) await download.scrollIntoViewIfNeeded()
      await page.screenshot({ path: resolve(output, `${width}-${scenario.name}.png`) })
      await page.addScriptTag({ content: readFileSync(resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js'), 'utf8') })
      const violations = await panel.evaluate(async element => (await window.axe.run(element, {
        runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
      })).violations.map(item => ({ id: item.id, targets: item.nodes.map(node => node.target) })))
      assert.deepEqual(violations, [])
      assert.deepEqual(errors, [])
      assert.equal(requests.filter(path => path === '/api/game/901').length, 1, 'manager reuses the shared game read')
      assert.equal(requests.filter(path => path === '/api/game/901/ad/state').length, stateReadsBeforeOpen, 'manager adds no service-state reads')
      assert.ok(!requests.some(path => /\/vpn\/config|\/ad\/targets/.test(path)), 'guidance reads no credentials or additional targets')
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'no page overflow')
      report.push({ width, scenario: scenario.name, vpnAccessRequired: scenario.proof,
        noticeVisible: await notice.isVisible(), axe: violations, gameReads: 1 })
      await page.close()
    }
  }
  writeFileSync(resolve(output, 'report.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report, null, 2))
} finally {
  await browser.close()
  await server.close()
}
