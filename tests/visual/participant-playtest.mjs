// Participant UI regression: all API calls and credentials are disposable fixtures.
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { chromium, expect } from '../../web/node_modules/@playwright/test/index.mjs'
import { serveAccountBuild } from './account-access-fixtures.mjs'
import { createCompetitionFixture } from './competition-fixtures.mjs'
import { createArenaFixture, arenaBrowserSetup } from './attack-arena-fixtures.mjs'
import { fixture as fallback } from './full-layout-fixtures.mjs'
import { resolveChromium } from './cdp.mjs'
import { repositoryRoot } from './route-catalog.mjs'

const baseline = process.argv.includes('--baseline')
const output = resolve(process.env.RSCTF_PARTICIPANT_OUTPUT || `${repositoryRoot}/visual-audit-output/participant-playtest/${baseline ? 'before' : 'after'}`)
mkdirSync(output, { recursive: true })
const server = await serveAccountBuild(resolve(process.env.RSCTF_PARTICIPANT_BUILD || `${repositoryRoot}/web/build`))
const browser = await chromium.launch({ executablePath: resolveChromium(), args: ['--no-sandbox'] })
const report = []
try {
  for (const width of [390, 320, 1440]) {
    const page = await browser.newPage({ viewport: { width, height: width === 320 ? 568 : 844 }, reducedMotion: 'reduce' })
    page.setDefaultTimeout(10000)
    const data = createCompetitionFixture(), arena = createArenaFixture('live-only', 8)
    const errors = [], unknown = []
    page.on('pageerror', error => { errors.push(error.message); console.error('Page error:', error.message) })
    data.game.title = 'Tryhard CTF A&D Finals — local fixture'
    data.game.allowUserSubmissions = false
    data.game.vpnAccessRequired = false
    data.game.challenges = Object.groupBy(data.challenges, challenge => challenge.category)
    data.responses['/api/config'].portMapping = 'PlatformProxy'
    data.responses['/api/game/901/scoreboard/combined'] = {
      items: [], divisions: [], generatedAt: Date.now(), isFrozenView: false, freeze: null, fullySettled: false,
      modes: Object.fromEntries(['jeopardy', 'attackDefense', 'koth'].map(mode => [mode,
        { active: mode !== 'koth', challengeCount: 1, weight: 0.5 }])),
    }
    data.challenges[0].type = 'AttackDefense'
    data.responses['/api/game/901/ad/state'] = {
      currentRound: 7, startRound: 1, epochTicks: 8, roundEndsAt: Date.now() + 60000,
      flagsReady: true, flagDeliveryFailures: 0, scoringPaused: false,
      services: [{ adTeamServiceId: 91, challengeId: 9001, selfHosted: false,
        containerIp: '10.13.40.8', containerPort: 8080,
        deliveryState: 'Managed', zipPatchEnabled: true, canReset: false }],
    }
    let tokenRevision = 1, sshReads = 0
    await page.addInitScript({ content: arenaBrowserSetup })
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: server.origin })
    await page.addInitScript(userId => {
      localStorage.setItem('rsctf-player-guide:' + userId, JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] }))
    }, data.profile.userId)
    await page.route('**/*', async route => {
      const req = route.request(), url = new URL(req.url()), path = url.pathname.toLowerCase()
      if (url.origin !== server.origin) return route.abort()
      if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
      if (path === '/api/game/901/ad/token') {
        if (req.method() === 'POST') {
          const body = req.postDataJSON()
          assert.equal(body.expectedRevision, tokenRevision)
          tokenRevision++
          return route.fulfill({ json: { token: 'ad_FIXTURE_NOT_A_REAL_CREDENTIAL', revision: tokenRevision,
            operationId: body.operationId, participationId: 7, teamId: 7 } })
        }
        return route.fulfill({ json: { exists: tokenRevision > 1, hint: 'ad_FIX…TIAL', canManage: true,
          revision: tokenRevision, participationId: 7, teamId: 7 } })
      }
      if (path === '/api/game/901/ad/ssh/key') { sshReads++; return route.fulfill({ json: {
        exists: false, revision: 1, fingerprint: '', algorithm: 'ssh-ed25519', platformGenerated: false,
      } }) }
      let result = data.fixture(url.href, req.method())
      if (result.status === 404) result = arena.fixture(url.href, req.method())
      if (result.status === 404) result = fallback(url.pathname + url.search, req.method(), 'User')
      if (result.status === 404) unknown.push(path)
      return route.fulfill({ status: result.status || 200, json: result.body })
    })
    for (const route of ['challenges', 'scoreboard', 'attack']) {
      await page.goto(`${server.origin}/games/901/${route}`)
      const nav = page.getByRole('navigation', { name: 'Game sections' })
      await expect(nav).toBeVisible().catch(async error => {
        await page.screenshot({ path: resolve(output, `${width}-${route}-failure.png`) })
        console.error('Fixture failures:', { errors, unknown, body: await page.locator('body').innerText() })
        throw error
      })
      await page.evaluate(() => document.fonts.ready)
      const geometry = await nav.locator('a').evaluateAll(links => links.map(link => {
        const box = link.getBoundingClientRect(), clip = link.parentElement.parentElement.getBoundingClientRect()
        return { label: link.textContent, left: box.left, right: box.right, clipLeft: clip.left, clipRight: clip.right }
      }))
      await page.screenshot({ path: resolve(output, `${width}-${route}.png`) })
      report.push({ width, route, geometry })
      if (!baseline) {
        for (const box of geometry) assert.ok(box.left >= box.clipLeft - 1 && box.right <= box.clipRight + 1, `${width}: clipped ${box.label}`)
        for (const link of await nav.locator('a').all()) {
          await link.focus()
          await page.keyboard.press('Shift')
          await expect(link).toBeFocused()
          assert.ok(await link.evaluate(el => getComputedStyle(el).outlineStyle !== 'none'), 'visible keyboard focus')
        }
        if (route === 'attack') {
          const inspector = page.locator('.inspector'), globe = page.locator('.arena-wrap')
          await expect(inspector).toBeVisible()
          const [listBox, globeBox] = await Promise.all([inspector.boundingBox(), globe.boundingBox()])
          if (width < 800) assert.ok(listBox.y + listBox.height <= globeBox.y + 1, 'mobile controls precede globe')
          else assert.ok(listBox.x >= globeBox.x + globeBox.width - 1, 'desktop globe remains left of inspector')
          await page.getByRole('tab', { name: 'Countries', exact: true }).focus()
          await page.keyboard.press('ArrowRight')
          await expect(page.getByRole('tab', { name: 'Teams', exact: true })).toHaveAttribute('aria-selected', 'true')
          await expect(page.getByRole('tabpanel', { name: 'Teams', exact: true })).toBeVisible()
        }
      }
    }
    await page.goto(`${server.origin}/games/901/challenges`)
    await page.getByRole('button', { name: 'A&D Toolkit', exact: true }).click()
    await page.getByRole('button', { name: 'Generate token', exact: true }).click()
    const token = page.getByRole('dialog', { name: 'Your new A&D API token' })
    await expect(token).toBeVisible()
    await page.screenshot({ path: resolve(output, `${width}-token-dialog.png`) })
    await page.addScriptTag({ content: readFileSync(resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js'), 'utf8') })
    const axe = await token.evaluate(async el => (await window.axe.run(el, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
    })).violations.map(item => ({ id: item.id, targets: item.nodes.map(node => node.target) })))
    report.push({ width, tokenAxe: axe })
    if (!baseline) {
      await expect(token.getByRole('button', { name: 'Close', exact: true })).toBeVisible()
      assert.deepEqual(axe, [])
      for (let tab = 0; tab < 8; tab++) {
        await page.keyboard.press('Tab')
        assert.ok(await token.evaluate(el => el.contains(document.activeElement)), 'token dialog traps focus')
      }
      await page.keyboard.press('Escape')
      await expect(token).toHaveCount(0)
      await expect(page.getByRole('dialog', { name: 'Attack & Defense — Toolkit' })).toBeVisible()
      await expect(page.getByRole('button', { name: 'Rotate token', exact: true })).toBeFocused()
      const toolkit = page.getByRole('dialog', { name: 'Attack & Defense — Toolkit' })
      await expect(toolkit.getByText(/This event uses ZIP patches only/)).toBeVisible()
      await expect(toolkit.getByRole('button', { name: 'Shell access (SSH)' })).toHaveCount(0)
      await expect(toolkit.getByRole('button', { name: 'Generate keypair' })).toHaveCount(0)
      assert.equal(sshReads, 0, 'ZIP-only event does not read unused SSH credentials')
      await toolkit.getByRole('button', { name: 'How to submit captured flags' }).click()
      await toolkit.getByRole('button', { name: 'Copy curl', exact: true }).click()
      const copied = await page.evaluate(() => navigator.clipboard.readText())
      const body = JSON.parse(copied.match(/-d '([^']+)'/)[1])
      for (const flag of body.flags) assert.match(flag, /^flag\{[A-Za-z0-9_-]{32}\}$/)
      await expect(toolkit.getByText(/Unknown flags return HTTP 200/)).toBeVisible()
      await toolkit.getByRole('button', { name: 'Copy curl', exact: true }).scrollIntoViewIfNeeded()
      await toolkit.screenshot({ path: resolve(output, `${width}-flag-example.png`) })
      await toolkit.getByRole('button', { name: 'Rotate token', exact: true }).click()
      await expect(token).toBeVisible()
      await token.getByRole('button', { name: 'Close', exact: true }).click()
      await expect(toolkit.getByRole('button', { name: 'Rotate token', exact: true })).toBeFocused()
      await page.keyboard.press('Escape')
      await expect(toolkit).toHaveCount(0)
      if (width < 800) await page.getByRole('button', { name: 'Open menu' }).click()
      else await page.getByRole('button', { name: 'Connection tools', exact: true }).click()
      await expect(page.getByText(/This event requires WireGuard/)).toBeVisible()
      await expect(page.getByRole('link', { name: 'Download .conf', exact: true })).toHaveAttribute('href', '/api/Game/901/Ad/Vpn/Config')
      await expect(page.getByRole('button', { name: 'WSRX Settings', exact: true })).toBeVisible()
      await page.screenshot({ path: resolve(output, `${width}-connection-tools.png`) })
      // Both Toolkit callers use the same token dialog; verify the second parent too.
      data.challenges[0].type = 'KingOfTheHill'
      await page.goto(`${server.origin}/games/901/challenges`)
      await page.getByRole('button', { name: 'KotH Toolkit', exact: true }).click()
      const koth = page.getByRole('dialog', { name: 'King of the Hill — Toolkit' })
      await koth.getByRole('button', { name: 'Rotate token', exact: true }).click()
      const kothToken = page.getByRole('dialog', { name: 'Your new API token (KotH + A&D)' })
      await expect(kothToken.getByRole('button', { name: 'Close', exact: true })).toBeVisible()
      await page.keyboard.press('Escape')
      await expect(kothToken).toHaveCount(0)
      await expect(koth).toBeVisible()
      await expect(koth.getByRole('button', { name: 'Rotate token', exact: true })).toBeFocused()
      report.push({ width, copiedBody: body, sshReads, zipOnly: 'pass', connectionTools: 'pass', kothFocus: 'pass' })
    } else {
      await page.goto(`${server.origin}/games/901/challenges`)
      await page.getByRole('button', { name: 'A&D Toolkit', exact: true }).click()
      const toolkit = page.getByRole('dialog', { name: 'Attack & Defense — Toolkit' })
      await toolkit.getByRole('button', { name: 'How to submit captured flags' }).click()
      await toolkit.getByRole('button', { name: 'Copy curl', exact: true }).scrollIntoViewIfNeeded()
      await toolkit.screenshot({ path: resolve(output, `${width}-flag-example.png`) })
    }
    assert.deepEqual(errors, [])
    assert.deepEqual(unknown, [])
    await page.close()
  }
  writeFileSync(resolve(output, 'report.json'), JSON.stringify(report, null, 2))
  console.log(`Participant ${baseline ? 'baseline captured' : 'regressions passed'}: ${output}`)
} finally {
  await browser.close()
  await server.close()
}
