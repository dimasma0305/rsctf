import { expect, test } from '@playwright/test'
import { createRequire } from 'node:module'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { aiChatFixture } from '../../tests/visual/ai-chat-links-fixtures.mjs'
import { fixture, player } from '../../tests/visual/full-layout-fixtures.mjs'
import { guideSetup } from '../../tests/visual/overview-pages-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
const axePath = createRequire(import.meta.url).resolve('axe-core/axe.min.js')
test.beforeAll(async () => {
  server = await serveAccountBuild(repositoryRoot + '/web/build')
})
test.afterAll(async () => {
  await server?.close()
})

for (const [routeName, endpoint, actionName] of [
  ['ai-chats', 'ai-chats', /^History/],
  ['solvers', 'solver-uploads', /^Download /],
]) {
  test(`${routeName} keeps loaded records and actions during a failed refresh`, async ({ page }) => {
    const records = aiChatFixture()
    let fail = false
    await page.clock.install()
    await page.addInitScript({ content: guideSetup })
    await page.route('**/api/**', async route => {
      const req = route.request()
      const url = new URL(req.url())
      if (fail && url.pathname.toLowerCase() === '/api/game/901/' + endpoint) {
        return route.fulfill({ status: 429, json: { title: 'Try again later' } })
      }
      const result = records.handle(req.url(), req.method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
    })
    await page.goto(server.origin + '/games/901/monitor/' + routeName)
    const action = page.getByRole('button', { name: actionName }).first()
    await expect(action).toBeVisible()
    fail = true
    // Reconnect after the completed request's deduplication interval.
    await page.clock.fastForward(3000)
    await page.evaluate(() => window.dispatchEvent(new Event('online')))
    const retry = page.getByRole('button', { name: 'Retry', exact: true })
    await expect(retry).toBeVisible()
    await expect(action).toBeVisible()
    await expect(page.getByText(/Showing the last loaded data/)).toBeVisible()
    fail = false
    await retry.press('Enter')
    await expect(retry).toBeHidden()
    await expect(action).toBeVisible()
  })
}

function reviewReport() {
  const now = Date.now()
  const team = (teamId, participationId, teamName) => ({
    teamId,
    participationId,
    teamName,
    status: 'Accepted',
    band: 'clean',
    score: 0,
    events: [],
    hard: 0,
    strong: 0,
    behavioral: 0,
    corroboration: 0,
  })
  const north = {
    ...team(7, 17, 'Northstar'),
    band: 'watch',
    score: 10,
    behavioral: 10,
    events: [
      { eventId: 101, time: now, type: 'Timing', tier: 'behavioral', scoreDelta: 10, appliedDelta: 10, counted: true },
      {
        eventId: 102,
        time: now - 1000,
        type: 'Context',
        tier: 'context',
        scoreDelta: 0,
        appliedDelta: 0,
        counted: false,
      },
    ],
  }
  // Signal rows carry a team ID only. Two participations make a shortcut unsafe.
  return {
    generatedAt: now,
    lastReconciledAt: now,
    pendingJobs: 0,
    reconciliationPending: false,
    suspicionList: [north, team(8, 18, 'Daybreak'), team(8, 19, 'Daybreak')],
    abnormalSolves: ['Northstar', 'Daybreak'].map((teamName, i) => ({
      teamName,
      teamId: 7 + i,
      challengeId: 9001,
      challengeName: 'Harbor Ledger',
      solveTime: now - i * 1000,
      type: 'Timing',
      details: 'Sample timeline',
    })),
    ipAnalysis: [],
    collusionGroups: [],
    identityOverlaps: [],
  }
}

async function accessible(page) {
  const issues = await page.evaluate(async () =>
    (await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa'] })).violations.map((v) => [
      v.id,
      v.nodes[0].target,
    ])
  )
  expect(issues).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
}

test('organizer filters teams and opens only unambiguous evidence by keyboard', async ({ page }) => {
  const report = reviewReport()
  const compact = page.viewportSize().width <= 320
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.addInitScript({
    content:
      guideSetup +
      `localStorage.setItem('rsctf-player-guide:${player.profile.userId}', localStorage.getItem('rsctf-player-guide:guest'))`,
  })
  await page.route('**/*', (route) => {
    const req = route.request()
    const url = new URL(req.url())
    if (url.origin !== server.origin) return route.abort()
    const path = url.pathname.toLowerCase()
    if (!/^\/(api\/|hub)/.test(path)) return route.continue()
    if (req.method() === 'GET' && path === '/api/game/901/cheatreport') return route.fulfill({ json: report })
    const result = fixture(path + url.search, req.method(), 'Monitor')
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/games/901/monitor/cheatcheck')
  await page.addScriptTag({ path: axePath })
  const teams = page.getByRole('region', { name: 'Suspicion rankings' })
  await expect(teams.getByRole('button', { name: /^Review evidence for/ })).toHaveCount(3)
  if (compact) await page.getByRole('button', { name: 'Filters', exact: true }).press('Enter')
  await page
    .getByRole('group', { name: 'Risk' })
    .getByRole('button', { name: /^Watch/ })
    .press('Space')
  await expect(teams.getByRole('button', { name: /^Review evidence for/ })).toHaveCount(1)
  await expect(teams.getByRole('button', { name: 'Review evidence for Northstar' })).toBeVisible()
  await page.getByRole('button', { name: 'Reset filters', exact: true }).press('Enter')
  await expect(teams.getByRole('button', { name: /^Review evidence for/ })).toHaveCount(3)
  await accessible(page)

  const tabs = page.getByRole('tablist', { name: 'Evidence categories' })
  const picker = page.getByRole('button', { name: /^Evidence categories/ })
  if (compact) {
    await expect(tabs).toBeHidden()
    await picker.press('Enter')
    await page.getByRole('menuitem', { name: /^Abnormal solves/ }).press('Enter')
  } else {
    await expect(picker).toBeHidden()
    await tabs.getByRole('tab', { name: /^Abnormal solves/ }).press('Enter')
  }
  await expect(page).toHaveURL(/#section=abnormal-solves/)
  const solves = page.getByRole('region', { name: 'Abnormal solve signals' })
  await expect(solves.getByText('Daybreak', { exact: true })).toBeVisible()
  await expect(solves.getByRole('button', { name: 'Review evidence for Daybreak' })).toHaveCount(0)
  const open = solves.getByRole('button', { name: 'Review evidence for Northstar' })
  await open.focus()
  await page.keyboard.press('Enter')
  const dialog = page.getByRole('dialog', { name: /Team review.*Northstar/ })
  const events = dialog.getByRole('region', { name: 'Evidence events' })
  const scopes = dialog.getByRole('group', { name: 'Score contribution' })
  await scopes.getByRole('button', { name: /^Scored/ }).press('Space')
  await expect(events.getByText('#101', { exact: true })).toBeVisible()
  await expect(events.getByText('#102', { exact: true })).toHaveCount(0)
  await scopes.getByRole('button', { name: /^Unscored/ }).press('Space')
  await expect(events.getByText('#101', { exact: true })).toHaveCount(0)
  await expect(events.getByText('#102', { exact: true })).toBeVisible()
  await expect(events.getByText('0 (not counted)', { exact: true })).toBeVisible()
  await accessible(page)
  await page.keyboard.press('Escape')
  await expect(open).toBeFocused()
})
