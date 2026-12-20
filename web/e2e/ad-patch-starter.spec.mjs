import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import JSZip from 'jszip'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture } from '../../tests/visual/admin-navigation-fixtures.mjs'
import { fixture as operations } from '../../tests/visual/ad-operations-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

test('clone dialog reads missing source revisions and explains the hosted defaults', async ({ page }) => {
  let detailReads = 0
  let allowDetail
  const detailReady = new Promise(resolveDetail => { allowDetail = resolveDetail })
  await page.route('**/api/**', async route => {
    const request = route.request()
    const url = new URL(request.url())
    const data = fixture(url.pathname + url.search, request.method())
    if (url.pathname === '/api/edit/games') {
      return route.fulfill({ json: { ...data.body, data: data.body.data.map(game => ({
        ...game, configurationRevision: 7, challengeConfigurationRevision: null,
      })) } })
    }
    if (url.pathname === '/api/edit/games/19') {
      detailReads++
      await detailReady
      return route.fulfill({ json: { ...data.body, configurationRevision: 7, challengeConfigurationRevision: 11 } })
    }
    return route.fulfill({ status: data.status ?? 200, json: data.body ?? null })
  })
  await page.goto(server.origin + '/admin/games')
  await page.getByRole('button', { name: /Clone/ }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByText('Checking the source event revision…')).toBeVisible()
  expect(detailReads).toBe(1)
  await expect(dialog.getByText('A&D services use RSCTF hosting. Self-hosting is disabled.')).toBeVisible()
  await expect(dialog.getByText('Player self-reset and SSH flag proof are disabled.')).toBeVisible()
  await expect(dialog.getByRole('button', { name: 'Clone Game' })).toBeDisabled()
  allowDetail()
  await expect(dialog.getByText('Checking the source event revision…')).toHaveCount(0)
  await dialog.getByRole('switch', { name: 'Clone challenges & flags' }).click()
  await expect(dialog.getByText('Settings after cloning')).toHaveCount(0)
})

test('closed hosted challenge shows paged file statuses on a narrow screen', async ({ page }) => {
  const game = createCompetitionFixture()
  game.responses['/api/game/901'].end = Date.now() - 60000
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  await page.setViewportSize({ width: 320, height: 800 })
  await page.route('**/api/**', async (route) => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.pathname.endsWith('/patch-archive')) {
      const next = url.searchParams.get('afterTeam') === '2' && url.searchParams.get('afterRevision') === '3'
      return route.fulfill({ json: { hasMore: !next, revisions: [{
        teamId: next ? 7 : 2, teamName: next ? 'Finches' : 'Owls', revision: next ? 1 : 3,
        changes: [{ path: 'src/example.py', kind: next ? 'Deleted' : 'Modified',
          ...(next ? {} : { hunks: [{ oldStart: 4, oldCount: 0, newStart: 5, newCount: 2 }] }) }],
      }] } })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await expect(page.getByText('Owls · Revision 3')).toBeVisible()
  const dialog = page.getByRole('dialog')
  await dialog.getByText('Changed lines', { exact: true }).click()
  await expect(dialog.getByText('Added in revision · 5–6', { exact: true })).toBeVisible()
  await dialog.getByRole('button', { name: 'Next page' }).click()
  await expect(page.getByText('Finches · Revision 1')).toBeVisible()
  await expect(dialog.getByText('Changed lines', { exact: true })).toHaveCount(0)
  await expect(page.getByRole('listitem').filter({ hasText: 'src/example.py · Deleted' })).toBeVisible()
  await dialog.getByRole('button', { name: 'First page' }).click()
  await expect(page.getByText('Owls · Revision 3')).toBeVisible()
  const archive = dialog.getByRole('region', { name: 'Deployed patches' })
  expect(await archive.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await archive.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(issue => issue.id))).toEqual([])
})

test('hosted SSH accepts the team’s own flag as a temporary unscored proof', async ({ page }) => {
  test.setTimeout(100000)
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const service = {
    adTeamServiceId: 91, challengeId: 9001, selfHosted: false, deliveryState: 'Managed',
    containerIp: '192.0.2.7', containerPort: 8080, sshRequiresFlag: true,
    allowOwnFlagForSshUnlock: true, sshProofExpiresAtRound: null, currentFlag: null,
  }
  const submissions = []
  let currentRound = 7
  let unavailable = false
  const key = { exists: true, jumpHost: '192.0.2.1:2222', platformGenerated: false }
  await page.route('**/api/**', async route => {
    const req = route.request()
    const url = new URL(req.url())
    const path = url.pathname.toLowerCase()
    if (path === '/api/game/901/ad/state' && unavailable) {
      return route.fulfill({ status: 503, json: { message: 'Temporarily unavailable' } })
    }
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound, services: [service], scoringPaused: false,
      roundStartedAt: Date.now() - 1000, roundEndsAt: Date.now() + 59000,
    } })
    if (path === '/api/game/901/ad/ssh/key') return route.fulfill({ json: key })
    if (path === '/api/game/901/ad/submit') {
      submissions.push(req.postDataJSON())
      service.sshProofExpiresAtRound = 9
      return route.fulfill({ json: { acceptedCount: 0, results: [{ status: 'ssh_proof' }] } })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await expect(page.getByText('SSH locked', { exact: true })).toBeVisible()
  await expect(page.getByText(/Submit a recent flag from your own service/)).toBeVisible()
  await expect(page.getByText('Defending', { exact: true })).toHaveCount(0)
  const input = page.locator('form input[type=password]').filter({ visible: true })
  await input.fill('fixture-proof')
  await input.press('Enter')
  await expect(page.getByText('SSH unlocked', { exact: true })).toBeVisible()
  await expect(page.getByRole('timer').filter({ hasText: 'expires at round 9' })).toBeVisible()
  await expect(input).toHaveValue('')
  expect(submissions).toEqual([{ flags: ['fixture-proof'], sshChallengeId: 9001 }])
  await input.fill('unsent-fixture')
  unavailable = true
  const retry = page.getByRole('button', { name: 'Retry A&D state' })
  await expect(retry).toBeVisible({ timeout: 25000 })
  await expect(page.getByText('SSH unlocked', { exact: true })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Copy IP:port' })).toHaveCount(0)
  await expect(input).toHaveCount(0)
  unavailable = false
  await retry.press('Enter')
  await expect(input).toHaveValue('unsent-fixture')
  await expect(page.getByText('SSH unlocked', { exact: true })).toBeVisible()
  expect(submissions).toHaveLength(1)
  currentRound = 9
  service.sshProofExpired = true
  service.sshProofExpiresAtRound = null
  await expect(page.getByText('Team SSH proof expired. Submit a fresh flag.')).toBeVisible({ timeout: 25000 })
  await expect(page.getByRole('timer').filter({ hasText: 'expires at round' })).toHaveCount(0)
  // A teammate submits from another session. The open card must catch up by polling.
  service.sshProofExpired = false
  service.sshProofExpiresAtRound = 11
  await expect(page.getByText('SSH unlocked', { exact: true })).toBeVisible({ timeout: 25000 })
  await expect(page.getByRole('timer').filter({ hasText: 'expires at round 11' })).toBeVisible()
  expect(submissions).toHaveLength(1)
  key.exists = false
  await page.reload()
  await expect(page.getByText(/Flag accepted. Register a team SSH key/)).toBeVisible()
  key.exists = true
  key.jumpHost = null
  service.allowOwnFlagForSshUnlock = false
  await page.reload()
  await expect(page.getByText(/SSH gateway unavailable/)).toBeVisible()
  await expect(page.getByText('SSH unlocked', { exact: true })).toHaveCount(0)
  await expect(page.getByText(/Submit another team’s flag from this challenge/)).toBeVisible()
  await expect(page.getByText(/Submit a recent flag from your own service/)).toHaveCount(0)
  // An older response omits the expiry. It cannot tell us the team is locked.
  key.jumpHost = '192.0.2.1:2222'
  delete service.sshProofExpiresAtRound
  delete service.sshProofExpired
  await page.reload()
  await expect(page.getByText(/Live unlock status is unavailable/)).toBeVisible()
  await expect(page.getByText(/^SSH (unlocked|locked)$/)).toHaveCount(0)
  await expect(page.getByRole('timer').filter({ hasText: 'expires at round' })).toHaveCount(0)
  expect(submissions).toHaveLength(1)
})

test('hosted service waits for a complete address before offering player controls', async ({ page }, info) => {
  test.setTimeout(75000)
  let snapshotAt = 1_777_000_000_123
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const service = { adTeamServiceId: 91, challengeId: 9001, selfHosted: false, deliveryState: 'Managed',
    zipPatchEnabled: true, canReset: true, previousImageAvailable: true, containerIp: '2001:db8::7', containerPort: 0 }
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      snapshotAt, flagsReady: true, currentRound: 1, services: [service],
    } })
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  const audit = async (locator, name) => {
    await locator.scrollIntoViewIfNeeded()
    await page.screenshot({ path: info.outputPath(name + '.png') })
    expect(await locator.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
    expect(await locator.evaluate(async el => (await window.axe.run(el, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
    })).violations.map(v => v.id))).toEqual([])
  }
  const waiting = page.getByRole('status').filter({ hasText: 'Waiting for your team' })
  const copy = page.getByRole('button', { name: 'Copy IP:port' })
  const reset = page.getByRole('button', { name: 'Reset', exact: true })
  await expect(waiting).toContainText('IP and port')
  await expect(copy).toHaveCount(0)
  await expect(reset).toHaveCount(0)
  await expect(page.getByText(/Restore previous image|Unlock ZIP patching|SSH edit history/i)).toHaveCount(0)
  await audit(waiting, 'service-waiting')

  // Let the open player panel pick up the new address on its normal refresh.
  service.containerPort = 8080
  await expect(copy).toHaveText('[2001:db8::7]:8080', { timeout: 25000 })
  await expect(waiting).toHaveCount(0)
  await expect(reset).toBeEnabled()
  const changed = page.getByRole('status').filter({ hasText: 'Your service address changed' })
  const updated = page.getByText(/^Last updated \d{2}:\d{2}:\d{2}$/)
  await expect(changed).toHaveCount(0)
  await expect(updated).toBeVisible()
  const firstRead = await updated.textContent()
  await audit(page.getByRole('group', { name: 'IP and port' }), 'service-ready')
  await page.evaluate(() => { navigator.clipboard.writeText = async text => { window.copied = text } })
  await copy.press('Enter')
  expect(await page.evaluate(() => window.copied)).toBe('[2001:db8::7]:8080')
  snapshotAt += 10_000
  service.containerPort = 8081
  await expect(changed).toBeVisible({ timeout: 25000 })
  await expect(copy).toHaveText('[2001:db8::7]:8081')
  expect(await updated.textContent()).not.toBe(firstRead)
  await audit(changed, 'service-address-changed')
  await copy.press('Enter')
  expect(await page.evaluate(() => window.copied)).toBe('[2001:db8::7]:8081')
})

test('closing a patch drawer keeps the ZIP and comparison and cancels deferred retries', async ({ page }) => {
  const game = createCompetitionFixture()
  game.responses['/api/game/901/scoreboard/combined'] = {
    items: [], divisions: [], generatedAt: Date.now(), isFrozenView: false, freeze: null, fullySettled: false,
    modes: Object.fromEntries(['jeopardy', 'attackDefense', 'koth'].map(mode => [mode,
      { active: mode !== 'koth', challengeCount: 1, weight: 0.5 }])),
  }
  game.responses['/api/game/901/scoreboard/page'] = {
    challenges: game.responses['/api/game/901/details'].challenges, items: [game.rank],
    total: 1, skip: 0, count: 30, snapshotVersion: 'fixture', updateTimeUtc: Date.now(), divisions: [], timelines: [],
  }
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const root = '/api/game/901/ad/challenges/9001'
  const attempts = []
  let limited = false
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001,
        zipPatchEnabled: true, deliveryState: 'Managed', containerIp: '10.13.40.8', containerPort: 8080 }],
    } })
    if (path === root + '/patch-preview') {
      if (req.method() === 'GET') return route.fulfill({ json: {
        treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
      } })
      attempts.push({ at: Date.now(), base: url.searchParams.get('base') })
      if (limited) {
        limited = false
        return route.fulfill({ status: 429, headers: { 'Retry-After': '2' }, json: { title: 'Too many requests' } })
      }
      return route.fulfill({ json: { patchAllowed: true, starterTree: 'a'.repeat(64), candidateTree: 'b'.repeat(64),
        baseRevision: 0, changes: [{ path: 'note.txt', kind: 'Added' }] } })
    }
    if (path === root + '/patch-revisions' || path === root + '/patch-activity') {
      expect(req.method()).toBe('GET')
      return route.fulfill({ json: [] })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges')
  // The compact list paginates the 100 fixture challenges.
  await page.getByLabel('Find a challenge', { exact: true }).fill(game.challenges[0].title, { timeout: 10000 })
  const panel = page.locator('[data-ad-patch-preview]')
  const open = async () => {
    // Cards prefix the title with the action. Compact list links add the category.
    await page.getByRole('region', { name: 'Challenge list' })
      .getByRole('link', { name: game.challenges[0].title }).click({ timeout: 10000 })
    await expect(panel).toBeVisible()
  }
  const close = async () => {
    await page.getByRole('button', { name: 'Close', exact: true }).click()
    await expect(panel).toHaveCount(0)
  }
  const draft = panel.getByText('local.zip', { exact: true })
  const compare = panel.getByRole('button', { name: 'Compare files' })
  const base = panel.getByRole('combobox', { name: 'Compare with' })
  const result = panel.getByText(/Files changed: 1/)
  await open()
  await panel.locator('input[type=file]').setInputFiles({ name: 'local.zip', mimeType: 'application/zip', buffer: Buffer.from('draft') })
  await base.selectOption('starter')
  await compare.click()
  await expect(result).toBeVisible()
  await close()
  await open()
  await expect(draft).toBeVisible()
  await expect(base).toHaveValue('starter')
  await expect(result).toBeVisible()
  expect(attempts).toHaveLength(1)

  await close()
  await page.getByRole('link', { name: 'Scoreboard', exact: true }).first().click({ timeout: 10000 })
  // Wait until the scoreboard has selected and canonicalized its initial tab.
  await expect(page).toHaveURL(/\/scoreboard#\w+/)
  await page.goBack()
  await expect(page).toHaveURL(/\/challenges#?$/)
  await expect(page.getByLabel('Find a challenge', { exact: true })).toHaveValue(game.challenges[0].title)
  await open()
  await expect(draft).toBeVisible()
  await expect(base).toHaveValue('starter')
  await expect(result).toBeVisible()
  expect(attempts).toHaveLength(1)

  limited = true
  await base.selectOption('latest')
  await compare.click()
  const retry = panel.getByRole('status').filter({ hasText: /retry automatically/i })
  await expect(retry).toBeVisible()
  await expect(compare).toBeDisabled()
  await expect(result).toBeVisible()
  expect(attempts.map(a => a.base)).toEqual(['starter', 'latest', 'latest'])
  expect(attempts[2].at - attempts[1].at).toBeGreaterThanOrEqual(1950)

  limited = true
  await compare.click()
  await expect(retry).toBeVisible()
  await close()
  await open()
  await expect(draft).toBeVisible()
  await expect(result).toHaveCount(0)
  await expect(compare).toBeEnabled()
  await panel.getByRole('button', { name: 'Clear selected patch ZIP' }).click()
  await close()
  await open()
  await expect(draft).toHaveCount(0)
  await expect(compare).toHaveCount(0)
  // Wait past the deferred comparison deadline and check no upload survived the close.
  await expect.poll(() => Date.now() - attempts[3].at).toBeGreaterThan(2700)
  expect(attempts).toHaveLength(4)
})

test('deployment preserves a 503 and owns the recovered job across revision switches', async ({ page }) => {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const root = '/api/game/901/ad/challenges/9001'
  const attempts = []
  let deployed = false
  let cooling = true
  let releaseReceipt
  const receipt = new Promise(resolveReceipt => { releaseReceipt = resolveReceipt })
  let releaseHistory
  const history = new Promise(resolveHistory => { releaseHistory = resolveHistory })
  let refreshingHistory = false
  let nextDeployAt = null
  const resetAt = Date.now()
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001,
        canReset: attempts.length > 0, previousImageAvailable: true, lastResetAt: resetAt,
        resetCooldownSecondsRemaining: attempts.length ? null : 300, replacementPending: false,
        lastReplacedAt: deployed ? nextDeployAt - 30000 : resetAt,
        deployAvailableAt: cooling ? resetAt + 30000 : nextDeployAt,
        zipPatchEnabled: true, deliveryState: 'Managed', containerIp: '10.13.40.8', containerPort: 8080 }],
    } })
    if (path === root + '/ssh-source') return route.fulfill({ json: { events: [], before: null } })
    if (path === root + '/patch-preview') return route.fulfill({ json: {
      treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
    } })
    if (path === root + '/patch-activity') return route.fulfill({ json: [] })
    if (path === root + '/patch-revisions') return route.fulfill({ json: [
      { revision: 2, commitId: '2'.repeat(64), treeId: 'c'.repeat(64), createdAt: 1700000001000 },
      { revision: 1, commitId: '1'.repeat(64), treeId: 'b'.repeat(64), createdAt: 1700000000000 },
    ] })
    if (path === root + '/patch-revisions/2/changes') return route.fulfill({ json: [{ path: 'second.txt', kind: 'Added' }] })
    if (path === root + '/patch-revisions/2/build') {
      if (deployed) {
        refreshingHistory = true
        await history
      }
      return route.fulfill({ json: {
        available: true, status: 'Ready', staged: true, attempt: 'b'.repeat(32), active: false, canActivate: !deployed,
      } })
    }
    if (path === root + '/patch-revisions/1/changes') return route.fulfill({ json: [{ path: 'note.txt', kind: 'Added' }] })
    if (path === root + '/patch-revisions/1/build') return route.fulfill({ json: {
      available: true, status: 'Ready', staged: true, attempt: 'a'.repeat(32), active: deployed, canActivate: !deployed,
      publishAfterTicks: 10,
    } })
    if (path === root + '/patch-revisions/1/activate') {
      expect(req.postDataJSON().publishAfterTicks).toBeUndefined()
      attempts.push(req.headers()['idempotency-key'])
      return route.fulfill({ status: 503, json: { title: 'Deployment temporarily unavailable' } })
    }
    if (path.startsWith('/api/game/901/ad/resetjobs/operations/')) {
      expect(path.split('/').at(-1)).toBe(attempts.at(-1))
      if (attempts.length === 1) return route.fulfill({ status: 404, json: { title: 'Reset job not found' } })
      await receipt
      deployed = true
      nextDeployAt = Date.now() + 30000
      return route.fulfill({ json: {
        gameId: 901, scopeKey: 'ad-service:91', kind: 'AdActivate', status: 'Succeeded', result: { reset: true },
      } })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await page.getByText('Team revision history', { exact: true }).click()
  await page.getByRole('button', { name: 'Changes in revision 1' }).click()
  const deploy = page.getByRole('button', { name: 'Deploy revision 1' })
  await expect(page.getByText(/Image verified\. Deploy when the service is ready/)).toBeVisible()
  await expect(page.getByText(/ready to deploy/i)).toHaveCount(0)
  const reset = page.getByRole('button', { name: 'Reset', exact: true })
  const rollback = page.getByRole('button', { name: 'Restore previous image' })
  await expect(deploy).toBeDisabled()
  await expect(deploy).toHaveAccessibleDescription(/Next ZIP deployment in \d+s/)
  await expect(reset).toBeDisabled()
  await expect(reset).toHaveAccessibleDescription(/Next starter reset in \d+s/)
  await expect(rollback).toBeEnabled()
  await expect(rollback).not.toHaveAttribute('aria-describedby')
  await expect(page.getByRole('button', { name: /SSH edit history|Compare ZIP with last SSH report/ })).toHaveCount(0)
  cooling = false
  await expect(deploy).toBeEnabled({ timeout: 25000 })
  await expect(reset).toBeDisabled()
  await expect(rollback).toBeEnabled()
  const publish = page.getByRole('checkbox', { name: 'Share this ZIP after 10 completed ticks' })
  await expect(publish).toHaveCount(0)
  await expect(page.getByText(/this ZIP is automatically shared after 10 completed ticks/)).toBeVisible()
  await deploy.press('Enter')
  await expect(page.getByText(/Deployment temporarily unavailable/)).toBeVisible()
  await expect(page.getByText(/Reset job not found/)).toHaveCount(0)
  await expect(deploy).toBeEnabled()
  await expect(reset).toBeEnabled()
  await deploy.press('Enter')
  const other = page.getByRole('button', { name: 'Deploy revision 2' })
  try {
    // The service poll deliberately still returns replacementPending=false.
    // The card must keep the action in flight even when history unmounts its button.
    await expect.poll(() => attempts.length).toBe(2)
    await expect(reset).toBeDisabled()
    await expect(rollback).toBeDisabled()
    await page.getByRole('button', { name: 'Changes in revision 2' }).click()
    await expect(other).toBeDisabled()
    for (const action of [reset, rollback, other]) {
      await expect(action).toHaveAccessibleDescription('A service change is in progress.')
    }
  } finally {
    releaseReceipt()
  }
  try {
    await expect(page.getByText('Revision 1 deployed.', { exact: true })).toBeVisible()
    await expect.poll(() => refreshingHistory).toBe(true)
    await expect(reset).toBeEnabled()
    await expect(rollback).toBeEnabled()
    await expect(rollback).not.toHaveAttribute('aria-describedby')
  } finally {
    releaseHistory()
  }
  await expect(other).toHaveAccessibleDescription(/Next ZIP deployment in \d+s/, { timeout: 5000 })
  await page.getByRole('button', { name: 'Changes in revision 1' }).click()
  await expect(page.getByText('Your service is running this image.')).toBeVisible()
  expect(attempts).toHaveLength(2)
  expect(new Set(attempts).size).toBe(2)
})

test('rapid revision switches cancel obsolete reads and reserve reload for terminal failures', async ({ page }) => {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const root = '/api/game/901/ad/challenges/9001'
  const reads = []
  const statuses = [429, 200, 503, 403, 200, 429, 200, 429, 429, 429, 429, 200]
  const downloads = []
  page.on('request', req => {
    if (req.url().includes('/source.zip')) downloads.push(req.url())
  })
  await page.clock.install()
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      currentRound: 1, flagsReady: true, services: [{ adTeamServiceId: 91, challengeId: 9001,
        deliveryState: 'Managed', zipPatchEnabled: true, containerIp: '10.13.40.8', containerPort: 8080 }],
    } })
    if (path === root + '/patch-preview') return route.fulfill({ json: {
      treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
    } })
    if (path === root + '/patch-activity') return route.fulfill({ json: [] })
    if (path === root + '/patch-revisions') return route.fulfill({ json: [3, 2, 1].map(revision => ({
      revision, commitId: String(revision).repeat(64), treeId: 'b'.repeat(64), createdAt: 1700000000000,
    })) })
    if (path.startsWith(root + '/patch-revisions/') && path.endsWith('/changes')) {
      const revision = Number(path.split('/').at(-2))
      reads.push({ revision, at: Date.now() })
      const status = statuses.shift() ?? 200
      return route.fulfill({ status, headers: { 'Retry-After': '2' },
        json: status === 200 ? [{ path: 'note-' + revision + '.txt', kind: 'Added' }] : {} })
    }
    if (path.startsWith(root + '/patch-revisions/') && path.endsWith('/build'))
      return route.fulfill({ json: { available: true, status: 'Ready', active: true } })
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await page.getByText('Team revision history', { exact: true }).click()
  const choose = revision => page.getByRole('button', { name: 'Changes in revision ' + revision }).press('Enter')
  const reload = page.getByRole('button', { name: 'Reload file changes' })
  const retrying = page.getByText('Comparison is busy. We’ll retry automatically.')
  await choose(3)
  await choose(2)
  await choose(1)
  await expect(retrying).toBeVisible({ timeout: 3500 })
  await expect(reload).toHaveCount(0)
  await expect(page.getByText('note-1.txt')).toBeVisible()
  expect(reads.map(read => read.revision)).toEqual([1, 1])
  expect(reads[1].at - reads[0].at).toBeGreaterThanOrEqual(1900)
  await choose(2)
  await expect(retrying).toBeVisible()
  await choose(1)
  await expect(reload).toBeVisible()
  await expect(page.getByText('note-1.txt')).toHaveCount(0)
  await reload.click()
  await expect(page.getByText('note-1.txt')).toBeVisible()
  await expect(reload).toHaveCount(0)
  await page.clock.fastForward(5000)
  expect(reads.map(read => read.revision)).toEqual([1, 1, 2, 1, 1])
  // A new selection inherits the deadline, never the previous row's result.
  await choose(3)
  await expect(retrying).toBeVisible()
  await choose(2)
  await expect(retrying).toBeVisible()
  await expect(page.getByText('note-2.txt')).toBeVisible()
  expect(reads.map(read => read.revision)).toEqual([1, 1, 2, 1, 1, 3, 2])
  expect(reads[6].at - reads[5].at).toBeGreaterThanOrEqual(1900)
  await expect(page.getByText('note-3.txt')).toHaveCount(0)
  await expect(reload).toHaveCount(0)
  // Keep the final selection alive past the fast retry budget. Even a late
  // result must not move a download button under the next revision selector.
  await choose(3)
  await expect(retrying).toBeVisible()
  const lastSelector = page.getByRole('button', { name: 'Changes in revision 1' })
  const offset = () => lastSelector.evaluate(el => el.offsetTop)
  const before = await offset()
  for (const expected of [9, 10, 11]) {
    await page.clock.fastForward(6000)
    await expect.poll(() => reads.length).toBe(expected)
    await expect(retrying).toBeVisible()
    await expect(reload).toHaveCount(0)
  }
  await page.clock.fastForward(21000)
  await expect(page.getByText('note-3.txt')).toBeVisible()
  const download = page.getByRole('button', { name: 'Download revision 3 ZIP' })
  await expect(download).toBeVisible()
  expect(await offset()).toBe(before)
  expect(await download.evaluate(el => el.getBoundingClientRect().top))
    .toBeGreaterThan(await lastSelector.evaluate(el => el.getBoundingClientRect().bottom))
  expect(downloads).toHaveLength(0)
  await expect(page.getByText('Failed to download')).toHaveCount(0)
})

test('open revision follows rollback and starter reset without reopening history', async ({ page }, info) => {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const root = '/api/game/901/ad/challenges/9001'
  let active = 2
  let lastResetAt = null
  const reads = []
  const observer = await page.context().newPage()
  const observed = []
  const refreshFailures = []
  let observerPort = 8080
  await page.context().route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state' && req.frame().page() === observer && refreshFailures.length) {
      return route.fulfill({ status: refreshFailures.shift(), headers: { 'Retry-After': '2' }, json: {} })
    }
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001,
        lastResetAt, canReset: true, previousImageAvailable: true, zipPatchEnabled: true,
        deliveryState: 'Managed', containerIp: '10.13.40.8', containerPort: req.frame().page() === observer ? observerPort : 8080 }],
    } })
    if (path === root + '/patch-preview') return route.fulfill({ json: {
      treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
    } })
    if (path === root + '/patch-activity') return route.fulfill({ json: [] })
    if (path === root + '/patch-revisions') return route.fulfill({ json: [2, 1].map(revision => ({
      revision, commitId: String(revision).repeat(64), treeId: 'b'.repeat(64), createdAt: 1700000000000,
    })) })
    if (path === root + '/patch-revisions/2/changes') return route.fulfill({ json: [{ path: 'note.txt', kind: 'Added' }] })
    if (path === root + '/patch-revisions/2/build') {
      const history = req.frame().page() === observer ? observed : reads
      history.push(active)
      return route.fulfill({ json: { available: true, status: active === 2 ? 'Replaced' : 'Ready', staged: active !== 2, active: active === 2, canActivate: false } })
    }
    for (const action of ['rollback', 'reset']) {
      if (path === '/api/game/901/ad/services/91/' + action && req.method() === 'POST')
        return route.fulfill({ status: 202, json: { id: action, status: 'Queued' } })
      if (path === '/api/game/901/ad/resetjobs/' + action) {
        active = action === 'reset' ? 0 : 3 - active
        lastResetAt = Date.now()
        return route.fulfill({ json: { id: action, status: 'Succeeded', result: { reset: true } } })
      }
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await page.getByText('Team revision history', { exact: true }).click()
  const changes = page.getByRole('button', { name: 'Changes in revision 2' })
  await changes.click()
  const running = page.getByText('Your service is running this image.')
  const ready = page.getByText(/^Image verified\. Deployment is unavailable\./)
  await expect(running).toBeVisible()
  await expect(page.getByRole('button', { name: 'Build revision 2' })).toHaveCount(0)
  await observer.goto(server.origin + '/games/901/challenges#9001')
  await observer.getByText('Team revision history', { exact: true }).click()
  const otherChanges = observer.getByRole('button', { name: 'Changes in revision 2' })
  await otherChanges.click()
  await expect(observer.getByText('Your service is running this image.')).toBeVisible()
  const upload = observer.locator('[data-ad-patch-preview] input[type=file]')
  await upload.setInputFiles({ name: 'pending.zip', mimeType: 'application/zip', buffer: Buffer.from('draft') })
  const draft = observer.getByText('pending.zip', { exact: true })
  await expect(draft).toBeVisible()
  // A replacement withdraws the endpoint while keeping the same team service.
  observerPort = 0
  await expect(observer.getByRole('status').filter({ hasText: 'Updating your service' }))
    .toContainText('Last known address: 10.13.40.8:8080', { timeout: 20000 })
  await expect(observer.getByRole('button', { name: 'Copy IP:port' })).toHaveCount(0)
  await expect(observer.getByRole('button', { name: 'Restore previous image' })).toHaveCount(0)
  await expect(draft).toBeHidden()
  observerPort = 8080
  await expect(observer.getByRole('button', { name: 'Copy IP:port' })).toHaveText('10.13.40.8:8080', { timeout: 20000 })
  await expect(observer.getByText(/Your service address changed/)).toHaveCount(0)
  await expect(draft).toBeVisible()
  await expect(otherChanges).toHaveAttribute('aria-expanded', 'true')
  refreshFailures.push(429, 503)
  const retry = observer.getByRole('button', { name: 'Retry A&D state' })
  await expect(retry).toBeVisible({ timeout: 20000 })
  await expect(draft).toBeHidden()
  await expect(observer.getByRole('button', { name: 'Copy IP:port' })).toHaveCount(0)
  await expect(observer.getByRole('button', { name: 'Restore previous image' })).toBeDisabled()
  await expect(draft).toBeVisible({ timeout: 15000 })
  await expect(otherChanges).toHaveAttribute('aria-expanded', 'true')
  // Keep the pointer off the notification stack during the keyboard sequence.
  await page.mouse.move(1, 1)
  for (const [name, expected] of [['Restore previous image', ready], ['Restore previous image', running], ['Reset', ready]]) {
    await page.getByRole('button', { name, exact: true }).press('Enter')
    await expect(expected).toBeVisible()
    await expect(changes).toHaveAttribute('aria-expanded', 'true')
    await expect(observer.getByText(expected === running
      ? 'Your service is running this image.'
      : /^Image verified\. Deployment is unavailable\./)).toBeVisible({ timeout: 25000 })
    await expect(otherChanges).toHaveAttribute('aria-expanded', 'true')
  }
  expect(reads).toEqual([2, 1, 2, 0])
  expect(observed).toEqual(reads)
  refreshFailures.push(403)
  await expect(observer.getByText(/Your A&D access was revoked/)).toBeVisible({ timeout: 20000 })
  await expect(draft).toHaveCount(0)
  await expect(upload).toHaveCount(0)
  await observer.close()
  await expect(page.getByText(/^(Rollback|Reset) finished$/)).toHaveCount(0, { timeout: 15000 })
  await ready.scrollIntoViewIfNeeded()
  expect(await ready.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await page.screenshot({ path: info.outputPath('restored.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await ready.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
})

test('team resets its hosted service and sees the completed result without crypto.randomUUID', async ({ page }) => {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const sent = []
  let polls = 0
  await page.addInitScript(() => Object.defineProperty(crypto, 'randomUUID', { value: undefined }))
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001,
        canReset: true, selfHosted: false, containerIp: '127.0.0.1', containerPort: 8080,
        lastCheckStatus: 'InternalError', previousImageAvailable: true }],
    } })
    if (path === '/api/game/901/ad/scoreboard') return route.fulfill({ json: {
      challenges: [{ challengeId: 9001, settledMultiplier: 2.15 }],
    } })
    if (path === '/api/game/901/ad/services/91/reset' && req.method() === 'POST') {
      sent.push(req.headers()['idempotency-key'])
      return route.fulfill({ status: 202, json: { id: 'reset-job', status: 'Queued' } })
    }
    if (path === '/api/game/901/ad/resetjobs/reset-job') {
      polls++
      return route.fulfill({ json: { id: 'reset-job', status: 'Succeeded', result: { reset: polls === 1 } } })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  const reset = page.getByRole('button', { name: 'Reset', exact: true })
  for (const width of [1440, 390, 320]) {
    await page.setViewportSize({ width, height: 844 })
    if (width === 1440) await page.goto(server.origin + '/games/901/challenges#9001')
    else await page.reload()
    for (const control of [page.getByText('Checker error', { exact: true }), page.getByText('Score ×2.15'),
      reset, page.getByRole('button', { name: 'Restore previous image' })]) {
      await expect(control).toBeVisible()
      expect(await control.evaluate(element => {
        const box = element.getBoundingClientRect()
        const label = element.querySelector('[class*="-label"]') ?? element
        return box.left >= 0 && box.right <= window.innerWidth && label.scrollWidth <= label.clientWidth + 1
      })).toBe(true)
    }
  }
  await reset.click()
  await expect(page.getByText('Your service has been rebuilt.')).toBeVisible()
  // The second request belongs to a fresh visit after a different operation.
  await page.reload()
  await reset.click()
  await expect(page.getByText('Another operation already replaced your service.')).toBeVisible()
  expect(polls).toBe(2)
  expect(new Set(sent).size).toBe(2)
  for (const id of sent) expect(id).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
})

test('team opens private BYOC source history and pages back to the legacy agent', async ({ page }) => {
  const game = createCompetitionFixture()
  await page.clock.install({ time: game.now + 600_000 })
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: true })
  const reads = []
  let lastSeen = game.now - 150_000
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001, selfHosted: true,
        deliveryState: 'ByocConnecting', containerIp: '', containerPort: 0 }],
    } })
    if (path === '/api/game/901/ad/byoc/setup/9001' || path === '/api/game/901/ad/byoc/compose/9001') {
      return route.fulfill({ contentType: 'application/octet-stream', body: 'fixture download',
        headers: { 'Content-Disposition': 'attachment; filename="challenge-named-attachment"' } })
    }
    if (path === '/api/game/901/ad/byoc/source/9001') {
      const before = url.searchParams.get('before')
      reads.push(before)
      return route.fulfill({ json: { before: before ? null : 2, events: [{
        revision: before ? 1 : 2, firstSeen: lastSeen, lastSeen,
        status: before ? 'legacyAgent' : 'observed', changes: before ? [] : [{ path: 'src/app.py', kind: 'modified' }],
      }] } })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  await expect(page.getByText(/run sh setup-901-9001\.sh/)).toBeVisible()
  for (const [button, filename] of [['Download setup script', 'setup-901-9001.sh'], ['Bring your own service', 'compose.yaml']]) {
    const downloaded = page.waitForEvent('download')
    await page.getByRole('button', { name: button, exact: true }).click()
    expect((await downloaded).suggestedFilename()).toBe(filename)
  }
  const open = page.getByRole('button', { name: 'Source history', exact: true })
  await expect(open).toBeVisible()
  expect(reads).toHaveLength(0)
  await open.click()
  const dialog = page.getByRole('dialog', { name: 'Source history' })
  await expect(dialog.getByText('Watching challenge source')).toBeVisible()
  const stale = dialog.getByText('Reports are out of date.', { exact: false })
  await expect(stale).toHaveCount(0)
  await page.clock.fastForward(40_000)
  await expect(stale).toBeVisible()
  expect(reads).toEqual([null])
  await dialog.locator('summary').click()
  await expect(dialog.getByText('src/app.py')).toBeVisible()
  await dialog.getByRole('button', { name: 'Older reports' }).click()
  await expect(dialog.getByText('Agent version does not report source')).toBeVisible()
  await expect(stale).toHaveCount(0)
  expect(reads).toContain('2')
  lastSeen = game.now + 40_000
  await dialog.getByRole('button', { name: 'Latest reports' }).click()
  await expect(dialog.getByText('Watching challenge source')).toBeVisible()
  await expect(stale).toHaveCount(0)
})

test('team can see sampled SSH edits to the same registered file', async ({ page }) => {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const reads = []
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: 1, services: [{ adTeamServiceId: 91, challengeId: 9001,
        selfHosted: false, containerIp: '127.0.0.1', containerPort: 8080 }],
    } })
    if (path === '/api/game/901/ad/challenges/9001/ssh-source') {
      reads.push(path)
      const at = Date.now() - 3600000
      return route.fulfill({ json: { before: null, events: [2, 1].map(revision => ({
        revision, firstSeen: at + revision, lastSeen: at + revision, status: 'observed',
        recoveryId: revision === 2 ? '4e13e9c5-7825-485d-bc88-227666c89302' : undefined,
        changes: [{ path: 'exercise.py', kind: revision === 1 ? 'present' : 'modified' }],
      })) } })
    }
    if (path === '/api/game/901/ad/challenges/9001/ssh-source/2/4e13e9c5-7825-485d-bc88-227666c89302/starter.zip') {
      return route.fulfill({ contentType: 'application/zip', body: 'private recovery fixture' })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  const open = page.getByRole('button', { name: 'SSH edit history', exact: true })
  await expect(open).toBeVisible()
  expect(reads).toHaveLength(0)
  await open.click()
  const dialog = page.getByRole('dialog', { name: 'SSH edit history' })
  await expect(dialog.getByText('SSH source observed')).toHaveCount(2)
  await expect(dialog.getByRole('button', { name: 'Download starter with SSH edits (revision 2)' })).toBeVisible()
  await expect(dialog.getByRole('button', { name: 'Download starter with SSH edits (revision 1)' })).toHaveCount(0)
  const downloaded = page.waitForEvent('download')
  await dialog.getByRole('button', { name: 'Download starter with SSH edits (revision 2)' }).click()
  expect((await downloaded).suggestedFilename()).toBe('ssh-revision-2.zip')
  await dialog.locator('summary').first().click()
  await expect(dialog.getByText('Modified', { exact: false }).first()).toBeVisible()
  await expect(dialog.getByText('Reports are out of date.', { exact: false })).toHaveCount(0)
  expect(reads).toHaveLength(1)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(open).toBeFocused()
})

test('admin opens the selected team’s BYOC reports from the operations table', async ({ page }) => {
  const reads = []
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
    if (url.pathname.endsWith('/ByocSource')) {
      reads.push(url.pathname)
      return route.fulfill({ json: { events: [], before: null } })
    }
    const result = operations(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, contentType: 'application/json', body: JSON.stringify(result.body ?? null) })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const open = page.locator('[data-ad-team="2"]').getByRole('button', { name: 'Source history' })
  await expect(open).toBeVisible()
  expect(reads).toEqual([])
  await open.click()
  const dialog = page.getByRole('dialog', { name: 'Source history' })
  await expect(dialog.getByText('No agent reports received yet.')).toBeVisible()
  expect(reads).toEqual(['/api/ad/admin/19/Services/11/ByocSource'])
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(open).toBeFocused()
})

async function openActivityFixture(page, respond, previewFailure) {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  Object.assign(game.responses['/api/game/901/challenges/9001'], { type: 'AttackDefense', adSelfHosted: false })
  const root = '/api/game/901/ad/challenges/9001'
  const clock = { tick: 9, stateStatus: 200 }
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/ad/state' && clock.stateStatus !== 200)
      return route.fulfill({ status: clock.stateStatus, json: {} })
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      flagsReady: true, currentRound: clock.tick, services: [{ adTeamServiceId: 91, challengeId: 9001,
        zipPatchEnabled: true, deliveryState: 'Managed', containerIp: '10.13.40.8', containerPort: 8080 }],
    } })
    if (path === root + '/patch-preview' && previewFailure?.()) return route.fulfill({ status: 503, json: {} })
    if (path === root + '/patch-preview') return route.fulfill({ json: {
      treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
    } })
    if (path === root + '/ssh-source') return route.fulfill({ json: { events: [], before: null } })
    if (path === root + '/patch-revisions') return route.fulfill({ json: [] })
    if (path === root + '/patch-activity') {
      expect(url.searchParams.get('teams')).toBe('true')
      return respond({ route, url, game, activityTick: clock.tick })
    }
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges#9001')
  return { panel: page.locator('[data-ad-patch-preview]'), clock, title: game.challenges[0].title }
}

test('patch preview recovers past three failed reads and retains controls on refresh failure', async ({ page }) => {
  await page.clock.install()
  let reads = 0
  const { panel } = await openActivityFixture(page, ({ route }) => route.fulfill({ json: [] }),
    () => [1, 2, 3, 5].includes(++reads))
  const retry = page.getByRole('button', { name: 'Retry patch preview' })
  await expect(retry).toBeVisible()
  await expect(page.getByText(/Patch settings could not refresh/)).toBeVisible()
  for (const n of [2, 3, 4]) {
    // The route counts requests before the client can schedule its next retry.
    // Let the response reach the panel before advancing the simulated clock.
    await expect(retry).toBeEnabled()
    const [preview] = await Promise.all([
      page.waitForResponse(response => response.url().toLowerCase().includes('/patch-preview')),
      page.clock.fastForward(n === 4 ? 22_000 : 6000),
    ])
    expect(preview.status()).toBe(n === 4 ? 200 : 503)
    expect(reads).toBe(n)
  }
  const starter = panel.getByRole('button', { name: 'Download starter ZIP' })
  await expect(starter).toBeVisible()
  await page.clock.fastForward(12_000)
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(retry).toBeVisible()
  await expect(retry).toBeEnabled()
  await expect(starter).toBeVisible()
  await page.clock.fastForward(6000)
  await expect(retry).toHaveCount(0)
  await expect(starter).toBeVisible()
  expect(reads).toBe(6)
})

test('private deployments retain the starter and team counts without ZIP sharing controls', async ({ page }) => {
  const { panel } = await openActivityFixture(page, ({ route, game }) => route.fulfill({ json: {
    challenge: game.challenges[0].title, delayTicks: 10, shareDeployedZips: false, next: null,
    items: [{ teamName: 'Finches', tick: 1, deployments: 2 }],
  } }))
  await panel.locator('summary').filter({ hasText: 'Patch activity across teams' }).click()
  await expect(panel.getByText('Finches')).toBeVisible()
  await expect(panel.getByText(/ZIP contents stay private/)).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toBeVisible()
  await expect(panel.getByRole('button', { name: /Browse team ZIPs|Download ZIP/ })).toHaveCount(0)
  await expect(panel.getByText(/automatically shared/)).toHaveCount(0)
})

for (const change of ['participation revoked', 'sharing disabled', 'activity denied']) {
  test('open ZIP directory drops cached downloads when ' + change, async ({ page }) => {
    await page.clock.install()
    let sharing = true
    let requests = 0
    const { panel, clock } = await openActivityFixture(page, ({ route, url }) => {
      requests++
      if (url.searchParams.has('zipOnly')) {
        if (change === 'activity denied') return route.fulfill({ status: 403, json: {} })
        sharing = false
      }
      return route.fulfill({ json: {
        challenge: 'Field Notes', delayTicks: 10, next: null, shareDeployedZips: sharing,
        items: [{
          teamName: 'Owls', tick: 6, deployments: 1,
          ...(sharing ? { zips: ['a513647e-a0ee-40a6-ada0-000000000001'] } : {}),
        }],
      } })
    })
    const browse = panel.getByRole('button', { name: 'Browse team ZIPs' })
    await browse.press('Enter')
    const dialog = page.getByRole('dialog', { name: 'Browse team ZIPs' })
    await expect(dialog.getByRole('button', { name: /Download ZIP.*Owls/ })).toBeVisible()
    expect(requests).toBe(1)
    if (change === 'participation revoked') {
      clock.stateStatus = 403
      await page.clock.fastForward(15_000)
      await expect(page.getByText(/Your A&D access was revoked/)).toBeVisible()
    } else {
      await dialog.getByRole('button', { name: 'Refresh activity' }).press('Enter')
    }
    await expect(dialog).toHaveCount(0)
    await expect(browse).toHaveCount(0)
    await expect(page.getByRole('button', { name: /Download ZIP.*Owls/, includeHidden: true })).toHaveCount(0)
    await expect.poll(() => page.evaluate(() => {
      const focused = document.activeElement
      return !!focused?.closest('[data-challenge-detail], [role="dialog"]') && !focused.closest('[inert]')
    })).toBe(true)
    if (change === 'sharing disabled') {
      await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toBeVisible()
      await panel.locator('summary').filter({ hasText: 'Patch activity across teams' }).press('Enter')
      await expect(panel.getByText('Owls')).toBeVisible()
      await expect(panel.getByText(/ZIP contents stay private/)).toBeVisible()
    }
    expect(requests).toBe(change === 'participation revoked' ? 1 : change === 'activity denied' ? 2 : 3)
  })
}

test('ZIP activity recovers after three 503s without a manual reload or duplicate tick read', async ({ page }) => {
  await page.clock.install()
  let reads = 0
  const { panel, clock } = await openActivityFixture(page, ({ route, activityTick }) => {
    reads++
    if (reads >= 2 && reads <= 4) {
      return route.fulfill({ status: 503, headers: { 'Retry-After': reads === 4 ? '75' : '1' }, json: {} })
    }
    return route.fulfill({ json: {
      challenge: 'Field Notes', delayTicks: 10, next: null,
      items: reads === 1 ? [] : [{ teamName: 'Finches', tick: 1, deployments: activityTick - 11 }],
    } })
  })
  const feed = panel.locator('details').filter({ hasText: 'Patch activity across teams' })
  await feed.locator('summary').click()
  await expect(feed.getByText('No deployments from other teams are visible yet.')).toBeVisible()
  await feed.getByRole('button', { name: 'Refresh activity' }).click()
  const retry = feed.getByRole('button', { name: 'Reload patch activity' })
  await expect(retry).toBeEnabled()
  await expect(panel.getByRole('button', { name: 'Browse team ZIPs' })).toBeVisible()
  await expect(feed.getByText('No deployments from other teams are visible yet.')).toHaveCount(0)
  for (const expected of [3, 4]) {
    await page.clock.fastForward(6000)
    await expect.poll(() => reads).toBe(expected)
    await expect(retry).toBeEnabled()
  }
  // A new round cannot bypass Retry-After. The successful retry covers that round.
  clock.tick = 12
  const nextClock = () => page.waitForResponse(res => res.url().toLowerCase().includes('/ad/state'))
  await Promise.all([nextClock(), page.clock.fastForward(65_000)])
  expect(reads).toBe(4)
  await page.clock.fastForward(17_000)
  await expect(feed.getByRole('cell')).toHaveText(['Finches', '1', '1'])
  await expect(retry).toHaveCount(0)
  await Promise.all([nextClock(), page.clock.fastForward(90_000)])
  expect(reads).toBe(5)
  clock.tick++
  await Promise.all([nextClock(), page.clock.fastForward(15_000)])
  await expect(feed.getByRole('cell')).toHaveText(['Finches', '1', '2'])
  expect(reads).toBe(6)
})

test('failed ZIP activity keeps directory access and keyboard focus through retries', async ({ page }) => {
  let reads = 0
  const { panel } = await openActivityFixture(page, ({ route, url }) => {
    if (url.searchParams.has('zipOnly')) return route.fulfill({ status: 503, json: {} })
    if (!url.searchParams.has('zipOnly') && [2, 3].includes(++reads))
      return route.fulfill({ status: 503, headers: { 'Retry-After': '60' }, json: {} })
    return route.fulfill({ json: { challenge: 'Field Notes', delayTicks: 10, next: null,
      items: reads === 1 ? [{ teamName: 'Owls', tick: 6, deployments: 1, zips: ['a513647e-a0ee-40a6-ada0-000000000001'] }] : [] } })
  })
  const summary = panel.locator('summary').filter({ hasText: 'Patch activity across teams' })
  await summary.press('Enter')
  await panel.getByRole('button', { name: 'Refresh activity' }).press('Enter')
  const retry = panel.getByRole('button', { name: 'Reload patch activity' })
  await expect(retry).toBeVisible()
  await expect(summary).toBeFocused()
  const browse = panel.getByRole('button', { name: 'Browse team ZIPs' })
  await browse.click()
  const search = page.getByRole('searchbox', { name: 'Search by team or tick' })
  await expect(search).toBeFocused()
  const directory = page.getByRole('dialog', { name: 'Browse team ZIPs' })
  await expect(directory.getByText(/Retrying automatically/)).toBeVisible()
  await expect(directory.getByRole('button', { name: /Download ZIP.*Owls/ })).toBeVisible()
  await search.press('Escape')
  await expect(search).toBeHidden()
  await expect(browse).toBeFocused()
  await retry.press('Enter')
  await expect.poll(() => reads).toBe(3)
  await expect(retry).toBeEnabled()
  await expect(summary).toBeFocused()
  await retry.press('Enter')
  await expect(retry).toHaveCount(0)
  await expect(summary).toBeFocused()
  await expect(panel.getByText('No deployments from other teams are visible yet.')).toBeVisible()
})

test('named ZIP deployment counts show the delay, team, challenge, tick and next page', async ({ page }) => {
  const publication = 'a513647e-a0ee-40a6-ada0-fb96e2f09111'
  const { panel, clock, title } = await openActivityFixture(page, ({ route, url, game, activityTick }) => {
    const next = url.searchParams.has('afterTeam')
    if (next) expect(url.searchParams.get('afterTick')).toBe('5')
    return route.fulfill({ json: {
      challenge: game.challenges[0].title, delayTicks: 3,
      items: activityTick < 10 ? [] : next ? [
        { teamName: 'Owls', tick: 4, deployments: 2 },
        { teamName: 'LongUnbrokenTeamNameForNarrowDisplays', tick: 3, deployments: 1 },
      ] : [
        { teamName: 'Kestrels', tick: 6, deployments: 1, zips: [publication] },
        { teamName: 'Night Herons', tick: 6, deployments: 3 },
        { teamName: 'Finches', tick: 5, deployments: 2 },
      ],
      next: activityTick >= 10 && !next ? { afterTeam: 8, afterTick: 5 } : null,
    } })
  })
  await expect(panel.getByText(/3-tick delay/)).toBeVisible()
  await panel.locator('summary').filter({ hasText: 'Patch activity across teams' }).press('Enter')
  await expect(panel.getByText('No deployments from other teams are visible yet.')).toBeVisible()
  await expect(panel.getByRole('button', { name: /Download ZIP/ })).toHaveCount(0)
  // The next observed tick refreshes an open feed without a manual reload.
  clock.tick = 10
  await expect(panel.getByText(title, { exact: true })).toBeVisible()
  await expect(panel.getByText('Finches')).toBeVisible({ timeout: 25000 })
  const table = panel.getByRole('table', { name: 'Successful ZIP deployments' })
  await expect(table.getByRole('columnheader')).toHaveText(['Team', 'Tick', 'ZIP deploys'])
  expect(await table.getByRole('columnheader', { name: 'Tick' }).evaluate(el => {
    const range = document.createRange()
    range.selectNodeContents(el)
    return range.getClientRects().length
  })).toBe(1)
  await expect(table.getByRole('row').filter({ hasText: 'Finches' }).getByRole('cell')).toHaveText(['Finches', '5', '2'])
  const activity = panel.locator('details').filter({ hasText: 'Patch activity across teams' })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await activity.evaluate(async el => (await window.axe.run(el)).violations.map(issue => issue.id))).toEqual([])
  expect(await activity.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await activity.screenshot({ path: test.info().outputPath('team-activity.png') })
  const shared = new JSZip()
  shared.file('note.txt', 'Shared by Kestrels')
  await page.route(`**/api/game/901/ad/challenges/9001/patch-activity/${publication}/source.zip`, async route => {
    await route.fulfill({ contentType: 'application/zip', body: await shared.generateAsync({ type: 'nodebuffer' }) })
  })
  await expect(activity.getByRole('button', { name: /Download ZIP/ })).toHaveCount(1)
  const download = page.waitForEvent('download')
  await activity.getByRole('button', { name: /Download ZIP.*Kestrels.*6/ }).press('Enter')
  expect((await download).suggestedFilename()).toContain(publication)
  await panel.getByRole('button', { name: 'Next page' }).click()
  await expect(activity.getByRole('button', { name: /Download ZIP/ })).toHaveCount(0)
  await expect(panel.getByText('Owls')).toBeVisible()
  await expect(table.getByText('LongUnbrokenTeamNameForNarrowDisplays')).toBeVisible()
  expect(await activity.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await expect(panel.getByText('Finches')).toHaveCount(0)
  await panel.getByRole('button', { name: 'Latest activity' }).click()
  await expect(panel.getByText('Finches')).toBeVisible()
})

test('upload explains automatic sharing even with no deployments and activity collapsed', async ({ page }) => {
  const { panel } = await openActivityFixture(page, ({ route }) => route.fulfill({ json: {
    challenge: 'Field Notes', delayTicks: 17, next: null, items: [],
  } }))
  await expect(panel.getByText(/other teams in your division automatically 17 ticks/)).toBeVisible()
  await expect(panel.getByText(/Successful deployments are shared/)).toBeHidden()
})

test('anonymous counts do not advertise automatic ZIP downloads', async ({ page }) => {
  const { panel } = await openActivityFixture(page, ({ route }) => route.fulfill({ json: [] }))
  await expect(panel.getByText('Patch activity across teams')).toBeVisible()
  await expect(panel.getByText(/other teams in your division automatically/)).toHaveCount(0)
})

test('ZIP search retains the last valid page while recovering from a temporary failure', async ({ page }) => {
  let reads = 0
  const { panel } = await openActivityFixture(page, ({ route, url }) => {
    if (url.searchParams.has('zipOnly') && ++reads === 1) return route.fulfill({ status: 429, json: {} })
    return route.fulfill({ json: { challenge: 'Field Notes', delayTicks: 10, next: null,
      items: [{ teamName: 'Owls', tick: 6, deployments: 1, zips: ['a513647e-a0ee-40a6-ada0-000000000001'] }] } })
  })
  await panel.getByRole('button', { name: 'Browse team ZIPs' }).click()
  const dialog = page.getByRole('dialog', { name: 'Browse team ZIPs' })
  const download = dialog.getByRole('button', { name: /Download ZIP.*Owls/ })
  await expect(download).toBeVisible()
  const search = dialog.getByRole('searchbox')
  await search.fill('Tick 8')
  await expect(download).toHaveCount(0)
  await search.fill('Round 6')
  await expect(download).toBeVisible()
  await search.fill('Tick 6')
  await expect(download).toBeVisible()
  expect(reads).toBe(0)
  await dialog.getByRole('button', { name: 'Refresh activity' }).click()
  await expect(dialog.getByText(/Retrying automatically/)).toBeVisible()
  await expect(download).toBeVisible()
  await expect(dialog.getByText(/Retrying automatically/)).toHaveCount(0)
  await expect(download).toBeVisible()
  expect(reads).toBe(2)
})

test('browse team ZIPs searches beyond page one and clears without closing the challenge', async ({ page }, info) => {
  const rows = Array.from({ length: 100 }, (_, i) => ({
    teamName: 'ZIP QA ' + String(1 + i % 10).padStart(2, '0'),
    tick: 100 - i, deployments: 1,
    zips: ['a513647e-a0ee-40a6-ada0-' + String(i).padStart(12, '0')],
  }))
  const { panel } = await openActivityFixture(page, ({ route, url }) => {
    const q = url.searchParams.get('search') ?? ''
    const before = Number(url.searchParams.get('afterTick') ?? 101)
    const matches = rows.filter(row => row.tick < before && (row.teamName.includes(q) || String(row.tick) === q))
    const items = matches.slice(0, 20)
    return route.fulfill({ json: { challenge: 'Field Notes', delayTicks: 10, items,
      next: matches.length > 20 ? { afterTeam: 10, afterTick: items.at(-1).tick } : null } })
  })
  const open = panel.getByRole('button', { name: 'Browse team ZIPs' })
  await open.press('Enter')
  const dialog = page.getByRole('dialog', { name: 'Browse team ZIPs' })
  const search = dialog.getByRole('searchbox')
  const downloads = dialog.getByRole('button', { name: /Download ZIP/ })
  await expect(downloads).toHaveCount(20)
  await dialog.getByRole('button', { name: 'Next page' }).click()
  await expect(dialog.getByText('Tick 80', { exact: true })).toBeVisible()
  const otherSize = info.project.name === 'compact' ? { width: 1440, height: 1000 } : { width: 320, height: 568 }
  await page.setViewportSize(otherSize)
  await expect(dialog.getByText('Tick 80', { exact: true })).toBeVisible()
  await page.setViewportSize(info.project.use.viewport)
  await dialog.getByRole('button', { name: 'Previous page' }).click()
  await expect(dialog.getByText('Tick 100')).toBeVisible()
  await search.fill('QA 10')
  await expect(downloads).toHaveCount(10)
  await expect(dialog.getByText('Tick 1', { exact: true })).toBeVisible()
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el)).violations.map(issue => issue.id))).toEqual([])
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await dialog.screenshot({ path: test.info().outputPath('zip-directory.png') })
  await search.fill('37')
  await expect(downloads).toHaveCount(1)
  await expect(downloads).toHaveAccessibleName(/ZIP QA 04.*Tick 37/)
  await search.fill('Round 36')
  await expect(downloads).toHaveAccessibleName(/ZIP QA 05.*Tick 36/)
  await search.fill('Tick 36')
  await expect(downloads).toHaveAccessibleName(/ZIP QA 05.*Tick 36/)
  await page.setViewportSize(otherSize)
  await expect(search).toHaveValue('Tick 36')
  await expect(downloads).toHaveAccessibleName(/ZIP QA 05.*Tick 36/)
  await page.setViewportSize(info.project.use.viewport)
  await search.fill('missing')
  await expect(dialog.getByText('No shared ZIPs match your search.')).toBeVisible()
  await search.press('Escape')
  await expect(downloads).toHaveCount(20)
  await search.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(open).toBeFocused()
})

test('admin enables only future team counts during a live ZIP event', async ({ page }) => {
  const writes = []
  let policy = { enabled: false, revision: 0, editable: false, canEnableLive: true }
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
    if (url.pathname.toLowerCase() === '/api/edit/games/19/ad/patch-activity') {
      if (request.method() === 'PUT') {
        writes.push(request.postDataJSON())
        policy = { enabled: true, teamDelayTicks: 10, revision: 1, editable: false }
      }
      return route.fulfill({ json: policy })
    }
    const { body = null, status = 200 } = fixture(url.pathname, request.method()) ?? {}
    return route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })
  })
  await page.goto(server.origin + '/admin/games/19/info#section=ad')
  const enable = page.getByRole('button', { name: 'Enable team counts' })
  const dialog = page.getByRole('dialog', { name: 'ZIP patch activity' })
  await enable.click()
  await expect(dialog.getByText(/Only new deployments count/)).toBeVisible()
  await dialog.getByRole('button', { name: 'Cancel' }).click()
  await expect(dialog).toBeHidden()
  expect(writes).toEqual([])
  await enable.click()
  await expect(dialog.getByText(/Only new deployments count/)).toBeVisible()
  await dialog.screenshot({ path: test.info().outputPath('enable-live.png'), animations: 'disabled' })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el)).violations.map(issue =>
    [issue.id, issue.nodes.map(node => node.failureSummary)]))).toEqual([])
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await dialog.getByRole('button', { name: 'Enable team counts' }).click()
  await expect(dialog).toBeHidden()
  expect(writes).toEqual([{ enabled: true, teamDelayTicks: 10, expectedRevision: 0, enableLive: true }])
  await page.reload()
  await expect(page.getByText(/10-tick delay/)).toBeVisible()
  await expect(enable).toHaveCount(0)
})

test('organizer opts into delayed deployment counts before the game', async ({ page }) => {
  page.setDefaultTimeout(10000)
  let policy = { enabled: false, revision: 0, editable: true }
  const writes = []
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
    if (url.pathname.toLowerCase() === '/api/edit/games/19/ad/patch-activity') {
      if (request.method() === 'PUT') {
        writes.push(request.postDataJSON())
        const { enabled, teamDelayTicks } = request.postDataJSON()
        policy = { enabled, teamDelayTicks, revision: policy.revision + 1, editable: true }
      }
      return route.fulfill({ json: policy })
    }
    const { body = null, status = 200 } = fixture(url.pathname, request.method()) ?? {}
    return route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })
  })
  await page.goto(server.origin + '/admin/games/19/info#section=ad')
  const edit = page.getByRole('button', { name: 'Edit visibility' })
  const dialog = page.getByRole('dialog', { name: 'ZIP patch activity' })
  const apply = dialog.getByRole('button', { name: 'Save visibility' })
  await edit.click()
  await expect(dialog.getByRole('radio', { name: /Private/ })).toBeChecked()
  await expect(apply).toBeDisabled()
  await dialog.getByText('Totals only', { exact: true }).click()
  await expect(apply).toBeEnabled()
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  expect(writes).toEqual([])
  await edit.click()
  await expect(dialog.getByRole('radio', { name: /Private/ })).toBeChecked()
  await dialog.getByText('By team', { exact: true }).click()
  const delay = dialog.getByLabel('Delay in completed ticks', { exact: true })
  await expect(delay).toHaveValue('10')
  await expect(dialog.getByText('After tick 20')).toBeVisible()
  await expect(apply).toBeInViewport({ ratio: 0.95 })
  expect(writes).toEqual([])
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el)).violations.map(issue => issue.id))).toEqual([])
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await dialog.screenshot({ path: test.info().outputPath('patch-visibility.png') })
  if (test.info().project.name === 'compact') await apply.click()
  else await apply.press('Enter')
  await expect(dialog).toBeHidden()
  expect(writes).toEqual([{ enabled: true, teamDelayTicks: 10, expectedRevision: 0 }])
  await expect(page.getByText(/10-tick delay/)).toBeVisible()
  await edit.click()
  await expect(delay).toHaveValue('10')
  await delay.fill('0')
  await expect(apply).toBeDisabled()
  await delay.fill('3')
  await expect(dialog.getByText('After tick 13')).toBeVisible()
  await apply.click()
  await expect(dialog).toBeHidden()
  expect(writes.at(-1)).toEqual({ enabled: true, teamDelayTicks: 3, expectedRevision: 1 })
  await expect(page.getByText(/3-tick delay/)).toBeVisible()
  await edit.click()
  await expect(delay).toHaveValue('3')
  await expect(apply).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  policy.editable = false
  await page.reload()
  await expect(page.getByText('Visibility locked')).toBeVisible()
  await expect(page.getByText(/3-tick delay/)).toBeVisible()
  await expect(edit).toHaveCount(0)
})

test('organizer registers a starter and sees the original after the event starts', async ({ page }) => {
  const challenge = '/api/edit/games/19/challenges/74'
  const zip = new JSZip()
  zip.file('Dockerfile', 'FROM scratch\n')
  const sshSources = [{ sourcePath: 'src/game.py', containerPath: '/app/game.py' }]
  zip.file('src/game.py', 'print(1)\n')
  zip.file('.rsctf-ssh.json', JSON.stringify(sshSources))
  const bytes = await zip.generateAsync({ type: 'nodebuffer' })
  const file = { name: 'starter.zip', mimeType: 'application/zip', buffer: bytes }
  let starter = null
  let started = false
  let byoc = false
  const writes = []
  const accessWrites = []
  const errors = []
  page.on('pageerror', error => errors.push(error.message))
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    if (!url.pathname.startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
    let { body = null, status = 200 } = fixture(url.pathname, req.method()) ?? {}
    if (url.pathname === challenge) body = { ...body, type: 'AttackDefense', adSelfHosted: byoc }
    if (url.pathname === '/api/edit/games/19') {
      body = { ...body, start: Date.now() + (started ? -1 : 1) * 3600_000, end: Date.now() + 7200_000 }
    }
    if (url.pathname === challenge + '/patch-starter') {
      if (req.method() === 'PUT') {
        writes.push({ expected: req.headers()['x-rsctf-expected-tree'], type: req.headers()['content-type'], body: req.postDataBuffer() })
        starter = { treeId: 'a'.repeat(64), archiveBytes: bytes.length, runtimeImageRef: null, awaitingImageBuild: true, sshSources,
          zipPatchEnabled: starter?.zipPatchEnabled ?? true, allowStarterDownload: starter?.allowStarterDownload ?? false }
      } else if (req.method() === 'PATCH') {
        const access = req.postDataJSON()
        accessWrites.push(access)
        starter = { ...starter, ...access }
      }
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(starter) })
    }
    return route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })
  })
  await page.goto(server.origin + '/admin/games/19/challenges/74')
  const panel = page.locator('[data-ad-patch-starter]')
  const input = panel.locator('input[type=file]')
  await expect(panel.getByRole('button', { name: 'Starter ZIP for team patches' })).toBeEnabled()
  await input.setInputFiles(file)
  await expect(panel.getByRole('button', { name: 'Clear selected starter ZIP' })).toBeVisible()
  expect(writes).toHaveLength(0)
  await panel.getByRole('button', { name: 'Save starter ZIP' }).click()
  await expect(panel.getByRole('status')).toContainText('aaaaaaaaaaaa')
  const downloads = panel.getByRole('switch', { name: 'Allow Starter ZIP downloads' })
  const sharing = panel.getByRole('switch', { name: 'Share deployed ZIPs with other teams' })
  const patches = panel.getByRole('switch', { name: 'Allow ZIP patches' })
  await expect(downloads).not.toBeChecked()
  await expect(patches).toBeChecked()
  await downloads.click()
  await expect(downloads).toBeChecked()
  await expect(sharing).toBeChecked()
  await sharing.click()
  await expect(sharing).not.toBeChecked()
  await expect(downloads).toBeChecked()
  await patches.click()
  await expect(patches).not.toBeChecked()
  expect(accessWrites).toEqual([{ allowStarterDownload: true }, { shareDeployedZips: false }, { zipPatchEnabled: false }])
  await expect(panel.getByText(/Hosted A&D ZIP-patch services are stateless/)).toBeVisible()
  await panel.getByText('Registered SSH source files (1)').click()
  await expect(panel.getByText('/app/game.py', { exact: true })).toBeVisible()
  await input.setInputFiles(file)
  await panel.getByRole('button', { name: 'Replace starter ZIP' }).click()
  await expect.poll(() => writes.length).toBe(2)
  await expect(panel.getByText('Build the challenge image before the game starts')).toBeVisible()
  const image = 'private.example/event/service@sha256:' + 'b'.repeat(64)
  starter = { ...starter, runtimeImageRef: image, awaitingImageBuild: false }
  await expect(panel.getByText('Original image · ' + image)).toBeVisible({ timeout: 30000 })
  expect(writes.map(r => r.expected)).toEqual([undefined, starter.treeId])
  for (const write of writes) {
    expect(write.type).toBe('application/zip')
    expect(write.body.equals(bytes)).toBe(true)
  }
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  const violations = await panel.evaluate(async element => {
    const report = await window.axe.run(element, { runOnly: { type: 'tag', values: ['wcag2a','wcag2aa','wcag21aa'] } })
    return report.violations.map(item => item.id)
  })
  expect(violations).toEqual([])
  expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  started = true
  await page.reload()
  await expect(panel.getByRole('status')).toContainText('Game started')
  await expect(panel.getByText('Original image · ' + image)).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Starter ZIP for team patches' })).toBeDisabled()
  byoc = true
  await page.reload()
  await expect(page.getByText('Self-hosted / Bring Your Own Container (BYOC)', { exact: true })).toBeVisible()
  const patching = page.getByRole('region', { name: 'Team patching' })
  await expect(patching.getByRole('heading', { name: 'ZIP patches' })).toBeVisible()
  await expect(patching.getByText('Teams patch on their own host.', { exact: false })).toBeVisible()
  await expect(patching.getByRole('heading', { name: 'SSH access' })).toBeVisible()
  await expect(panel).toHaveCount(0)
  const hosting = patching.getByRole('switch', { name: /Self-hosted/ })
  await hosting.focus()
  await page.keyboard.press('Space')
  await expect(patching.getByRole('status')).toHaveText('Save the hosting change to upload a starter ZIP.')
  await expect(panel).toHaveCount(0)
  expect(writes).toHaveLength(2)
  expect(errors).toEqual([])
})

for (const outcome of ['ready', 'failed']) test(`player opens a hosted challenge from the Toolkit and saves a private patch (${outcome})`, async ({ page }) => {
  let patchAllowed = true
  let previewPath = 'contracts/version.txt'
  let candidateTree = 'b'.repeat(64)
  const reducedMotion = page.viewportSize()?.width === 320
  if (reducedMotion) await page.emulateMedia({ reducedMotion: 'reduce' })
  const game = createCompetitionFixture()
  const challenge = '/api/game/901/challenges/9001'
  game.challenges[0].type = 'AttackDefense'
  game.challenges[1].type = 'AttackDefense'
  Object.assign(game.responses[challenge], { type: 'AttackDefense', adSelfHosted: false })
  const base = new JSZip().file('Dockerfile', 'FROM scratch\n').file('contracts/Setup.sol', 'fixture')
  const starter = await base.generateAsync({ type: 'nodebuffer' })
  const candidate = await base.file('contracts/version.txt', 'candidate').generateAsync({ type: 'nodebuffer' })
  const root = '/api/game/901/ad/challenges/9001'
  const writes = []
  const revisions = []
  let buildAttempt = null
  let buildPhase = 'Queued'
  let buildRetries = 0
  let historyUnavailable = false
  const buildReadTimes = []
  let publishedRounds = []
  let staged = false
  let deployed = false
  let legacyDownload = false
  let patchUnlocked = false
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === root + '/patch-unlock') {
      const { flag } = req.postDataJSON()
      if (flag === 'flag{unavailable}') return route.fulfill({ status: 503, json: { title: 'Service unavailable' } })
      if (flag === 'flag{wrong}') return route.fulfill({ status: 400, json: { title: 'Invalid flag' } })
      expect(flag).toBe('flag{example}')
      patchUnlocked = true
      return route.fulfill({ status: 204 })
    }
    if (path === root + '/patch-activity') return route.fulfill({ json: publishedRounds })
    if (path === root + '/patch-starter' && !(legacyDownload || patchUnlocked)) return route.fulfill({ status: 404 })
    if (path === root + '/patch-starter') return route.fulfill({
      headers: { 'Content-Type': 'application/zip', 'Content-Disposition': 'attachment; filename="starter.zip"' },
      body: starter,
    })
    if (path === root + '/patch-preview') {
      if (req.method() === 'GET') return route.fulfill({
        json: { treeId: 'a'.repeat(64), archiveBytes: starter.length, zipPatchEnabled: true, allowStarterDownload: legacyDownload || patchUnlocked,
          starterDownloadAfterUnlock: !legacyDownload, patchPolicy: { editableDirectory: 'contracts', protectedFiles: ['contracts/Setup.sol'], preserveExecutablePermissions: true }, patchUnlocked },
      })
      writes.push(req.postDataBuffer())
      const base = url.searchParams.get('base')
      expect(base).toBe(writes.length > 2 ? 'starter' : 'latest')
      const same = base === 'latest' && revisions.length > 0
      return route.fulfill({ json: { patchAllowed, starterTree: 'a'.repeat(64), candidateTree: patchAllowed === true ? candidateTree : 'c'.repeat(64), baseRevision: revisions.length,
        comparisonRevision: base === 'latest' ? revisions.length : undefined,
        changes: same ? [] : [{ path: previewPath, kind: previewPath === 'contracts/version.txt' ? 'Added' : 'Modified' }] } })
    }
    if (path === root + '/patch-revisions') {
      if (req.method() === 'GET') return historyUnavailable
        ? route.fulfill({ status: 503, json: { title: 'Fixture history temporarily unavailable' } })
        : route.fulfill({ json: revisions })
      expect(req.headers()['x-rsctf-expected-revision']).toBe('0')
      expect(req.headers()['x-rsctf-expected-service']).toBe('91')
      expect(req.postDataBuffer().equals(candidate)).toBe(true)
      revisions.push({ revision: 1, commitId: '1'.repeat(64), parentId: '2'.repeat(64), treeId: 'b'.repeat(64), createdAt: 1700000000000 })
      buildAttempt = 'bb071404-0670-4655-94dd-726e8ea59254'
      historyUnavailable = outcome === 'failed'
      return route.fulfill({ json: revisions[0] })
    }
    if (path === root + '/patch-revisions/1/changes') return route.fulfill({
      json: [{ path: 'contracts/version.txt', kind: 'Added' }],
    })
    if (path === root + '/ssh-source') return route.fulfill({ json: {
      before: null, events: [{ revision: 8, status: 'observed', trackedFiles: 1, changes: [] }],
    } })
    if (path === root + '/patch-revisions/1/ssh-comparison') {
      expect(url.searchParams.get('service')).toBe('91')
      expect(url.searchParams.get('commit')).toBe(revisions[0].commitId)
      return route.fulfill({ json: { report: { revision: 8, lastSeen: 1700000000000, trackedFiles: 2,
        changes: [{ path: 'src/ssh-only.py', kind: 'Deleted' }] } } })
    }
    if (path === root + '/patch-revisions/1/build') {
      expect(url.searchParams.get('service')).toBe('91')
      expect(url.searchParams.get('commit')).toBe(revisions[0].commitId)
      if (req.method() === 'POST') {
        expect(buildPhase).toBe('Failed')
        buildRetries++
        buildPhase = 'Queued'
      } else {
        expect(req.method()).toBe('GET')
        buildReadTimes.push(Date.now())
      }
      if (buildPhase === 'Failed') return route.fulfill({ json: {
        available: true, status: 'Failed', attempt: buildAttempt, elapsedMs: 139547,
        failureCode: 'BuildStorageExceeded', staged: false, canActivate: false, active: false,
      } })
      if (buildPhase === 'Queued') {
        return route.fulfill({ json: { available: true, status: 'Queued', attempt: buildAttempt } })
      }
      if (buildPhase === 'Building') {
        return route.fulfill({ json: { available: false, status: 'Building', attempt: buildAttempt } })
      }
      if (buildPhase === 'Verifying') return route.fulfill({ json: {
        available: true, status: 'Building', phase: 'Verifying', attempt: buildAttempt, elapsedMs: 120000,
      } })
      return route.fulfill({ json: { available: true, status: buildAttempt ? 'Ready' : null, attempt: buildAttempt, staged,
        canActivate: staged && !deployed, active: deployed } })
    }
    if (path === root + '/patch-revisions/1/activate') {
      expect(req.method()).toBe('POST')
      expect(req.postDataJSON()).toEqual({ service: 91, attempt: buildAttempt })
      expect(req.headers()['idempotency-key']).toMatch(/^[0-9a-f-]{36}$/)
      return route.fulfill({ status: 202, json: { id: 'deployment', status: 'Queued' } })
    }
    if (path === '/api/game/901/ad/resetjobs/deployment') {
      deployed = true
      return route.fulfill({ json: { id: 'deployment', status: 'Succeeded' } })
    }
    if (path === root + '/patch-revisions/1/source.zip') {
      expect(url.searchParams.get('commit')).toBe(revisions[0].commitId)
      return route.fulfill({ contentType: 'application/zip', body: candidate })
    }
    if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
      currentRound: 1, startRound: null, epochTicks: 12, flagsReady: true, flagDeliveryFailures: 0, scoringPaused: false,
      services: [
        { adTeamServiceId: 91, challengeId: 9001, deliveryState: 'Managed', canReset: false, snapshotAvailable: false,
          containerIp: '10.13.40.8', containerPort: 8080, zipPatchEnabled: true },
        { adTeamServiceId: 93, challengeId: game.challenges[1].id, selfHosted: true, deliveryState: 'ByocHealthy' },
        { adTeamServiceId: 92, challengeId: 98765, challengeTitle: 'Hidden service', deliveryState: 'Managed' },
      ],
    } })
    if (path === '/api/game/901/ad/ssh/key') return route.fulfill({ json: { exists: true, jumpHost: '127.0.0.1:22022' } })
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/challenges')
  const challengeSearch = page.getByLabel('Find a challenge', { exact: true })
  await challengeSearch.fill('unmatched-challenge-xyz')
  await expect(page.getByRole('heading', { name: 'No matching challenges' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Reset filters', exact: true })).toHaveCount(1)
  await page.getByRole('button', { name: 'A&D Toolkit' }).click()
  const toolkit = page.getByRole('dialog')
  await toolkit.getByRole('button', { name: 'Patch your service' }).click()
  await expect(toolkit.getByRole('link', { name: 'Hidden service' })).toHaveCount(0)
  await expect(toolkit.getByRole('link', { name: game.challenges[1].title, exact: true })).toHaveCount(0)
  await toolkit.getByRole('link', { name: game.challenges[0].title, exact: true }).click()
  await expect(page).toHaveURL(/#9001-/)
  const panel = page.locator('[data-ad-patch-preview]')
  await expect(panel).toBeVisible()
  await expect(panel.getByText('contracts/Setup.sol', { exact: true })).toBeVisible()
  await expect(panel.getByText('Your starter ZIP becomes available after unlock.')).toBeVisible()
  await expect(page.getByText('SSH is disabled for this challenge. Use ZIP patches to edit your service.')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Copy ssh command' })).toHaveCount(0)
  await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toHaveCount(0)
  // Exercise history within this workspace. Reloading below starts a new draft lifetime.
  const flagInput = panel.getByRole('textbox', { name: 'Flag', exact: true })
  await expect(page.getByRole('heading', { name: /A&D Warmup/ })).toBeVisible()
  await flagInput.fill('unsent draft')
  await page.goBack()
  await expect(page).toHaveURL(/\/challenges$/)
  await expect(panel).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'A&D Toolkit' })).toBeFocused()
  await page.goForward()
  await expect(page).toHaveURL(/#9001-/)
  await expect(page.getByRole('heading', { name: /A&D Warmup/ })).toBeVisible()
  await expect(flagInput).toHaveValue('unsent draft')
  await page.getByRole('button', { name: 'Close', exact: true }).click()
  await expect(panel).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'A&D Toolkit' })).toBeFocused()
  await page.goBack()
  await expect(flagInput).toHaveValue('unsent draft')
  legacyDownload = true
  await page.reload()
  await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toBeVisible()
  legacyDownload = false
  await page.reload()
  await expect(panel.getByRole('button', { name: 'Unlock ZIP patching' })).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toHaveCount(0)
  await expect(panel.getByLabel('Preview a patch ZIP')).toHaveCount(0)
  await panel.screenshot({ path: test.info().outputPath('patch-locked.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await panel.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(issue => issue.id))).toEqual([])
  await expect(flagInput).toHaveValue('')
  await expect(flagInput).toHaveAttribute('type', 'text')
  await expect(flagInput).toHaveAttribute('placeholder', /flag/i)
  await expect(panel.getByRole('button', { name: 'Unlock ZIP patching' })).toBeDisabled()
  await flagInput.fill('flag{unavailable}')
  const unavailable = page.waitForResponse(response => response.url().endsWith('/patch-unlock') && response.status() === 503)
  await flagInput.press('Enter')
  await unavailable
  // The simulated 503 triggers the global automatic reporter. This fixture
  // does not serve its reporting endpoint, so close the resulting failure
  // notice before continuing with the hosted-patch controls beneath it.
  const reportNotice = page.locator('[id="error-inbox-latest"]')
  await expect(reportNotice.getByText('Automatic reporting failed.')).toBeVisible()
  await reportNotice.getByRole('button', { name: 'Dismiss error report notice' }).click()
  await expect(reportNotice).toBeHidden()
  await expect(flagInput).toBeEnabled()
  await expect(page.locator('[data-flag-verdict]')).toHaveCount(0)

  await flagInput.fill('flag{wrong}')
  await flagInput.press('Enter')
  const denied = page.getByRole('dialog', { name: 'Flag Denied' })
  await expect(denied.getByText('Enter a valid recent flag recovered from your own service.')).toBeVisible()
  const retry = denied.getByRole('button', { name: 'Try again' })
  await expect(retry).toBeFocused()
  await retry.press('Escape')
  await expect(denied).toHaveCount(0)
  await expect(flagInput).toBeFocused()
  await expect(flagInput).toHaveValue('flag{wrong}')

  await flagInput.fill('flag{example}')
  await flagInput.press('Enter')
  const accepted = page.getByRole('dialog', { name: 'Flag Accepted' })
  await expect(accepted.getByText('ZIP patching is unlocked for your team.')).toBeVisible()
  await expect(accepted.getByText('Challenge value')).toHaveCount(0)
  const sparks = accepted.locator('[data-flag-verdict] i')
  await expect(sparks).toHaveCount(12)
  expect(await sparks.first().evaluate(el => getComputedStyle(el).animationName !== 'none')).toBe(!reducedMotion)
  await accepted.getByRole('button', { name: 'Continue to ZIP patching' }).click()
  const upload = panel.getByLabel('Preview a patch ZIP')
  await expect(upload).toBeVisible()
  await expect(panel.getByText('contracts/Setup.sol', { exact: true })).toBeVisible()
  await expect(upload).toBeFocused()
  await expect(upload).toHaveText('Choose patch ZIP')
  await expect(panel.getByRole('button', { name: 'Download starter ZIP' })).toBeVisible()
  await panel.screenshot({ path: test.info().outputPath('patch-unlocked.png') })
  const activity = panel.getByText('Patch activity across teams', { exact: true })
  await activity.click()
  await expect(panel.getByText('No rounds are available yet.')).toBeVisible()
  publishedRounds = [{ round: 3, deployments: 2 }]
  await panel.getByRole('button', { name: 'Refresh activity' }).click()
  const totals = panel.getByRole('table', { name: 'Successful ZIP deployments' })
  await expect(totals.getByRole('columnheader')).toHaveText(['Tick', 'ZIP deploys'])
  await expect(totals.getByRole('cell')).toHaveText(['3', '2'])
  await activity.click()
  const downloaded = page.waitForEvent('download')
  await panel.getByRole('button', { name: 'Download starter ZIP' }).click()
  expect((await downloaded).suggestedFilename()).toBe('starter.zip')
  // A compact-screen download toast can cover the lower action row. Move the
  // pointer away so Mantine's hover-to-pause timer can dismiss it.
  await page.mouse.move(0, 0)
  await expect(page.locator('[id="blob-download:patch-starter:901:9001"]')).toBeHidden({ timeout: 15000 })
  const input = panel.locator('input[type=file]')
  await input.setInputFiles({ name: 'candidate.zip', mimeType: 'application/zip', buffer: candidate })
  await expect(panel.getByRole('button', { name: 'Clear selected patch ZIP' })).toBeVisible()
  expect(writes).toHaveLength(0)
  await panel.getByRole('button', { name: 'Compare files' }).click()
  await expect(panel.getByRole('status')).toContainText('Files changed: 1')
  await expect(panel.getByRole('listitem')).toHaveText('Added · contracts/version.txt')
  expect(writes).toHaveLength(1)
  expect(writes[0].equals(candidate)).toBe(true)
  expect(revisions).toHaveLength(0)
  await panel.getByRole('button', { name: 'Save private revision' }).click()
  await expect(panel.getByText('Revision 1 saved. Your service keeps running.')).toBeVisible()
  const savedBuild = panel.getByRole('region', { name: 'Saved revision build' })
  await expect(savedBuild.getByText('Build queued')).toBeVisible()
  await expect(savedBuild.getByText(/Building does not change your live service/)).toBeVisible()
  if (outcome === 'ready') await expect(panel.locator('details').filter({ hasText: 'Team revision history' })).not.toHaveAttribute('open')
  await savedBuild.screenshot({ path: test.info().outputPath('saved-build-queued.png') })
  const captureViewport = page.viewportSize()
  await page.setViewportSize({ width: captureViewport.width, height: 1600 })
  await panel.scrollIntoViewIfNeeded()
  await panel.screenshot({ path: test.info().outputPath('saved-revision.png') })
  await page.setViewportSize(captureViewport)
  expect(deployed).toBe(false)
  expect(buildAttempt).not.toBeNull()
  if (outcome === 'ready') {
    await page.getByRole('button', { name: 'Close', exact: true }).click()
    await expect(panel).toHaveCount(0)
    await challengeSearch.fill(game.challenges[0].title)
    // Reopening makes one immediate read. Subsequent polls must stay spaced.
    const priorReads = buildReadTimes.length
    await page.getByRole('region', { name: 'Challenge list' })
      .getByRole('link', { name: game.challenges[0].title }).click()
    await expect(savedBuild.getByText('Build queued')).toBeVisible()
    await expect.poll(() => buildReadTimes.length).toBe(priorReads + 1)
    buildReadTimes.splice(0, priorReads)
    await expect(savedBuild.getByText('Revision 1 saved. Your service keeps running.')).toBeVisible()
    await expect(panel.getByRole('button', { name: 'Save private revision' })).toHaveCount(0)
    expect(revisions).toHaveLength(1)
  }
  if (outcome === 'failed') {
    await expect(panel.getByRole('button', { name: 'Reload revision history' })).toBeVisible()
    buildPhase = 'Failed'
    await expect(savedBuild.getByText('Build failed. Your service keeps running.')).toBeVisible({ timeout: 25000 })
    await expect(savedBuild.getByText(/storage budget/)).toBeVisible()
    await expect(savedBuild.getByText('Elapsed: 139 s')).toBeVisible()
    await expect(panel.getByRole('button', { name: 'Deploy revision 1' })).toHaveCount(0)
    await savedBuild.screenshot({ path: test.info().outputPath('saved-build-failed.png') })
    await savedBuild.getByRole('button', { name: 'Build revision 1' }).click()
    await expect(savedBuild.getByText('Build queued')).toBeVisible()
    expect(buildRetries).toBe(1)
    expect(revisions).toHaveLength(1)
    expect(deployed).toBe(false)
    return
  }
  await panel.getByText('Team revision history').click()
  await expect(panel.getByText('111111111111')).toBeVisible()
  await panel.getByRole('button', { name: 'Changes in revision 1' }).click()
  await expect(panel.getByText('Build queued')).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Build revision 1' })).toHaveCount(0)
  buildPhase = 'Building'
  await panel.getByRole('button', { name: 'Compare ZIP with last SSH report' }).click()
  await expect(panel.getByRole('status').filter({ hasText: 'SSH report 8' })).toContainText('Differences in this ZIP: 1')
  await expect(panel.getByText('src/ssh-only.py')).toBeVisible()
  await expect(panel.getByText('Waiting for the challenge builder to reconnect.')).toBeVisible({ timeout: 25000 })
  buildPhase = 'Verifying'
  await expect(savedBuild.getByText('Verifying the built image…')).toBeVisible({ timeout: 25000 })
  await expect(savedBuild.getByText('Elapsed: 120 s')).toBeVisible()
  buildPhase = 'Ready'
  await expect(panel.getByText(/^Candidate ready\./)).toBeVisible({ timeout: 25000 })
  // Expanding the same revision must not mount a second completion poller.
  for (let i = 1; i < buildReadTimes.length; i++) expect(buildReadTimes[i] - buildReadTimes[i - 1]).toBeGreaterThan(12000)
  staged = true
  await panel.getByRole('button', { name: 'Reload build status' }).click()
  await expect(panel.getByText(/^Image verified and ready to deploy\./)).toBeVisible()
  expect(deployed).toBe(false)
  await panel.getByRole('button', { name: 'Deploy revision 1' }).click()
  await expect(panel.getByText('Your service is running this image.')).toBeVisible()
  await expect(panel.getByRole('button', { name: 'Deploy revision 1' })).toHaveCount(0)
  await expect(panel.locator('details').getByRole('listitem')).toHaveText([
    'Added · contracts/version.txt', 'Deleted · src/ssh-only.py',
  ])
  const revisionDownload = page.waitForEvent('download')
  await panel.getByRole('button', { name: 'Download revision 1 ZIP' }).click()
  expect((await revisionDownload).suggestedFilename()).toBe('patch-revision-1.zip')
  await expect(panel.getByRole('button', { name: 'Save private revision' })).toHaveCount(0)
  await panel.getByRole('button', { name: 'Compare files' }).click()
  await expect(panel.getByText(/Compared with revision 1\.\s*No files changed\./)).toBeVisible()
  await panel.getByRole('combobox', { name: 'Compare with' }).selectOption('starter')
  await expect(panel.getByText(/Compared with revision 1\./)).toHaveCount(0)
  await panel.getByRole('button', { name: 'Compare files' }).click()
  await expect(panel.getByText(/Compared with the starter ZIP\.\s*Files changed: 1/)).toBeVisible()
  await panel.getByText('Team revision history', { exact: true }).click()
  // Server policy verdicts control saving, including an absent verdict during
  // a mixed-version rollout. Never infer permission from the displayed diff.
  for (const verdict of [false, undefined]) {
    patchAllowed = verdict
    previewPath = verdict === false ? 'contracts/FeePool.sol' : 'Dockerfile'
    await input.setInputFiles({ name: 'invalid-patch.zip', mimeType: 'application/zip', buffer: candidate })
    await panel.getByRole('button', { name: 'Compare files' }).focus()
    await page.keyboard.press('Enter')
    await expect(panel.getByRole('listitem').filter({ hasText: previewPath })).toBeVisible()
    const viewport = page.viewportSize()
    await page.setViewportSize({ width: viewport.width, height: 1600 })
    await panel.scrollIntoViewIfNeeded()
    await panel.screenshot({ path: test.info().outputPath(`patch-policy-${verdict === false ? 'blocked' : 'unchecked'}.png`) })
    await page.setViewportSize(viewport)
    await expect(panel.getByText('Keep executable permissions unchanged for starter files. New files must be non-executable.')).toBeVisible()
    await expect(panel.getByRole('alert')).toContainText(verdict === false ? 'executable permissions' : 'Compare files again before saving')
    await expect(panel.getByRole('button', { name: 'Save private revision' })).toBeDisabled()
    expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
    expect(await panel.evaluate(async element => (await window.axe.run(element, {
      runOnly: { type: 'tag', values: ['wcag2a','wcag2aa','wcag21aa'] },
    })).violations.map(item => ({ id: item.id, nodes: item.nodes.map(node => ({ target: node.target, reason: node.failureSummary })) })))).toEqual([])
    expect(revisions).toHaveLength(1)
    await panel.getByRole('button', { name: 'Clear selected patch ZIP' }).click()
    await expect(panel.getByRole('alert')).toHaveCount(0)
    await expect(panel.getByRole('button', { name: 'Save private revision' })).toHaveCount(0)
  }
  patchAllowed = true
  previewPath = 'contracts/version.txt'
  candidateTree = 'd'.repeat(64)
  await input.setInputFiles({ name: 'corrected-patch.zip', mimeType: 'application/zip', buffer: candidate })
  await panel.getByRole('button', { name: 'Compare files' }).click()
  await expect(panel.getByRole('alert')).toHaveCount(0)
  await expect(panel.getByRole('button', { name: 'Save private revision' })).toBeEnabled()
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await panel.evaluate(async element => (await window.axe.run(element, {
    runOnly: { type: 'tag', values: ['wcag2a','wcag2aa','wcag21aa'] },
  })).violations.map(item => item.id))).toEqual([])
  expect(await panel.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
})
