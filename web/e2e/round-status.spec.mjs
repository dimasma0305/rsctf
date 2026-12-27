import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

async function checkAccessibility(page, region) {
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  const issues = await region.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(issue => issue.id))
  expect(issues).toEqual([])
}

async function roundFixture(page, { ranked = false, jeopardyOnly = false } = {}) {
  const game = createCompetitionFixture()
  if (!jeopardyOnly) game.challenges[0].type = 'AttackDefense'
  const rows = ranked ? Array.from({ length: 31 }, (_, i) => ({
    ...game.rank, id: i + 1, rank: i + 1, name: i === 30 ? game.rank.name : 'Other ' + i,
    firstBloods: i === 0 ? 2 : 0, projectedScore: 50, score: 50, components: { jeopardy: { score: 50 }, attackDefense: { score: 50 } },
  })) : []
  if (ranked) {
    game.responses['/api/game/901'].teamName = game.rank.name
    game.responses['/api/game/901/scoreboard/combined'] = {
      individualFirstBloods: [{ name: "Verified player", rank: 1, firstBloods: 1 }],
      items: rows, divisions: [], generatedAt: Date.now(), isFrozenView: false, freeze: null, fullySettled: false,
      modes: Object.fromEntries(['jeopardy', 'attackDefense', 'koth'].map(mode => [mode,
        { active: mode !== 'koth', challengeCount: 1, weight: 0.5 }])),
    }
  }
  const clock = {
    scoringPaused: true, scoringPausedAt: game.now - 60_000, startRound: 1, epochTicks: 8,
  }
  const board = {
    ...clock, latestRound: 340, currentRoundEndsAt: game.now - 36_000, tickSeconds: 120,
    started: true, currentEpoch: 43, isFrozenView: false, challenges: [],
    teams: rows.map(row => ({ teamName: row.name, participationId: row.id, rank: row.rank, services: [], epochs: [],
      settledTotal: 50, projectedTotal: 50 })),
    evidence: { eligibleFlags: 10, defenseOpportunities: 10 },
  }
  const state = {
    ...clock, currentRound: 340, roundEndsAt: board.currentRoundEndsAt, flagsReady: true,
    flagDeliveryFailures: 0, services: [],
  }
  const reads = { state: 0, failures: [] }
  await page.route('**/*', async route => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
    if (path === '/api/game/901/scoreboard/page') {
      if (ranked) {
        const query = url.searchParams
        const count = Number(query.get('count'))
        const skip = query.has('locateTeam') ? 30 : Number(query.get('skip'))
        const filtered = rows.filter(row => row.name.includes(query.get('search') ?? ''))
        return route.fulfill({ json: {
          challenges: game.responses['/api/game/901/details'].challenges, items: filtered.slice(skip, skip + count),
          total: filtered.length, skip, count, snapshotVersion: 'fixture', updateTimeUtc: game.now, divisions: [], timelines: [],
        } })
      }
      return route.fulfill({ json: { challenges: { Web: [game.challenges[0]] }, items: [], total: 0 } })
    }
    if (path === '/api/game/901/ad/state') {
      reads.state++
      const failure = reads.failures.shift()
      if (failure === 'stall') return
      if (failure) return route.fulfill({ status: failure, json: { title: 'Unavailable' } })
      return route.fulfill({ json: state })
    }
    if (path === '/api/game/901/ad/scoreboard') return route.fulfill({ json: board })
    const result = game.fixture(url.pathname + url.search, req.method())
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  return { board, reads }
}

test('Find My Team clears unmatched filters and locates the next page on all boards', async ({ page }) => {
  await roundFixture(page, { ranked: true })
  for (const tab of ['ad', 'overall', 'jeopardy']) {
    await page.goto(server.origin + '/games/901/scoreboard#' + tab)
    const search = page.getByRole('searchbox', { name: /search team/i })
    await search.fill('missing team', { timeout: 10000 })
    await expect(page.getByText('No teams match the current filters.')).toBeVisible()
    await page.getByRole('button', { name: /find my team/i }).click()
    await expect(search).toHaveValue('')
    await expect(page.locator('[data-team-name="TCP1P"]')).toBeVisible()
    await expect(page.getByText('No teams ranked yet.')).toHaveCount(0)
  }
})

test('public A&D clock freezes at the pause instant and resumes without private team reads', async ({ page }) => {
  const { board, reads } = await roundFixture(page)
  await page.goto(server.origin + '/games/901/scoreboard#ad')
  const timer = page.getByRole('timer', { name: /Round 340/ })
  await expect(timer).toContainText('Scoring paused · 0:24')
  await expect(timer).toHaveAccessibleName('Round 340, Scoring paused · 0:24')
  expect(await timer.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true)
  await checkAccessibility(page, timer)
  await expect(timer).toContainText('Scoring paused · 0:24')
  board.scoringPaused = false
  board.scoringPausedAt = null
  board.currentRoundEndsAt = Date.now() + 120_000
  await expect(timer).toContainText(/next tick 1:\d\d/, { timeout: 18_000 })
  expect(reads.state).toBe(0)
})

test('challenge status recovers after a failed initial read without reloading', async ({ page }) => {
  const { reads } = await roundFixture(page)
  reads.failures.push(503, 503)
  await page.goto(server.origin + '/games/901/challenges')
  const strip = page.getByRole('region', { name: 'Scoring status' })
  await expect(strip.getByRole('button', { name: 'Retry' })).toBeVisible()
  await expect(strip).toContainText('Round status unavailable')
  await expect(strip.getByRole('timer')).toHaveText('24s')
  await expect(strip.getByRole('status')).toHaveText('Scoring paused')
  await expect(strip.getByRole('button', { name: 'Retry' })).toHaveCount(0)
  expect(reads.state).toBe(3)
})

test('a refused round read stays actionable without automatic retries', async ({ page }) => {
  const { reads } = await roundFixture(page)
  reads.failures.push(403)
  // Challenge details can arrive before event timing. Loading that timing is
  // not a transition from warmup to live and must not trigger a second read.
  const timing = Promise.withResolvers()
  await page.route('**/api/game/901', async route => {
    await timing.promise
    await route.fallback()
  })
  await page.clock.install()
  try {
    await page.goto(server.origin + '/games/901/challenges', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('[aria-label="Scoring status"]')).toBeAttached()
    await page.clock.fastForward(1000)
    expect(reads.state).toBe(0)
  } finally {
    timing.resolve()
  }
  const strip = page.getByRole('region', { name: 'Scoring status' })
  await expect(strip).toContainText('Round status unavailable')
  await page.clock.fastForward(5000)
  await checkAccessibility(page, strip)
  expect(reads.state).toBe(1)
  await strip.getByRole('button', { name: 'Retry' }).click()
  await expect(strip.getByRole('timer')).toHaveText('24s')
  expect(reads.state).toBe(2)
})

test('a stalled request times out and a fresh round arrives without a page reload', async ({ page }) => {
  const { reads } = await roundFixture(page)
  reads.failures.push('stall')
  await page.goto(server.origin + '/games/901/challenges', { waitUntil: 'domcontentloaded' })
  const strip = page.getByRole('region', { name: 'Scoring status' })
  await expect(strip).toContainText('Loading round status')
  await expect(strip.getByRole('timer')).toHaveText('24s', { timeout: 25_000 })
  expect(reads.state).toBe(2)
})

test('first blood discovery does not push the scoreboard loader down', async ({ page }) => {
  await roundFixture(page, { ranked: true, jeopardyOnly: true })
  const details = Promise.withResolvers()
  const board = Promise.withResolvers()
  await page.route('**/api/game/901/details', async route => {
    await details.promise
    await route.fallback()
  })
  await page.route('**/api/game/901/scoreboard/page*', async route => {
    await board.promise
    await route.fallback()
  })
  try {
    await page.goto(server.origin + '/games/901/scoreboard')
    const loader = page.locator('main [data-loading-state="section"]').first()
    await expect(loader).toBeVisible()
    const y = (await loader.boundingBox()).y
    details.resolve()
    await expect(page.locator('[data-team-summary]')).toContainText('TCP1P')
    await expect(loader).toBeVisible()
    expect(Math.abs((await loader.boundingBox()).y - y)).toBeLessThanOrEqual(1)
    await expect(page.getByRole('button', { name: 'First blood standings' })).toHaveCount(0)
  } finally {
    details.resolve()
    board.resolve()
  }
  await expect(page.getByRole('button', { name: 'First blood standings' })).toBeVisible()
  await expect(page.getByRole('searchbox', { name: /search team/i })).toBeVisible()
})

test('first blood standings separate player credit from team-only wins', async ({ page }) => {
  await roundFixture(page, { ranked: true })
  await page.goto(server.origin + '/games/901/scoreboard#overall')
  const control = page.getByRole('button', { name: 'First blood standings' })
  await control.press('Enter')
  const panel = page.locator('[id="' + await control.getAttribute('aria-controls') + '"]')
  await expect(panel.getByText('Verified player')).toBeVisible()
  await expect(panel.getByText('Other 0', { exact: true })).toBeVisible()
  await expect(panel.getByText('2', { exact: true })).toBeVisible()
  await expect(panel.getByText('1', { exact: true })).toBeVisible()
  await checkAccessibility(page, panel)
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await control.press('Space')
  await expect(control).toBeFocused()
  await expect(panel).toBeHidden()
})
