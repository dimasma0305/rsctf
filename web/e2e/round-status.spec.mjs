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

async function roundFixture(page) {
  const game = createCompetitionFixture()
  game.challenges[0].type = 'AttackDefense'
  const clock = {
    scoringPaused: true, scoringPausedAt: game.now - 60_000, startRound: 1, epochTicks: 8,
  }
  const board = {
    ...clock, latestRound: 340, currentRoundEndsAt: game.now - 36_000, tickSeconds: 120,
    started: true, currentEpoch: 43, isFrozenView: false, challenges: [], teams: [],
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
  await page.clock.install()
  await page.goto(server.origin + '/games/901/challenges')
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
