import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture as readiness } from '../../tests/visual/event-readiness-fixtures.mjs'
import { fixture as operations } from '../../tests/visual/ad-operations-fixtures.mjs'
import { gradingFixture } from '../../tests/visual/writeup-grading-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })

test('Ops discovers published addresses on a live tick without losing the team filter', async ({ page }, info) => {
  let published = false
  let snapshots = 0
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const response = path.includes('/ad/') ? operations(path, request.method()) : readiness(path, request.method())
    if (path.endsWith('/ad/State')) {
      snapshots++
      const team = response.body.teams[0]
      const services = team.services.slice(0, 2).map((service, i) => ({
        ...service, selfHosted: false,
        containerIp: published ? '10.13.41.' + (40 + i) : i ? '' : '10.13.41.40',
        containerPort: published ? 8080 : 0,
        containerGuid: published ? 'test-' + i : null,
        lastCheckStatus: 'Checking', lastCheckId: null,
      }))
      response.body.teams = [{ ...team, services }]
    }
    if (path.endsWith('/ad/Live')) {
      response.body.serverTime = Date.now()
      response.body.services = [1, 2].map(adTeamServiceId => ({
        adTeamServiceId, lastCheckStatus: published ? 'Ok' : 'Checking', lastCheckId: published ? adTeamServiceId : null,
      }))
    }
    await route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const table = page.getByRole('table', { name: 'Attack-defense team service status' })
  const search = page.getByRole('searchbox', { name: 'Team name' })
  await expect(table.getByText('Stargazers')).toBeVisible()
  await search.fill('Stargaz')
  await expect(table.getByRole('button', { name: 'Copy IP:port' })).toHaveCount(0)
  published = true
  await expect(table.getByText('10.13.41.40:8080', { exact: true })).toBeVisible({ timeout: 13000 })
  await expect(table.getByText('10.13.41.41:8080', { exact: true })).toBeVisible()
  await expect(table.getByText('Ok', { exact: true })).toHaveCount(2)
  await expect(search).toHaveValue('Stargaz')
  await expect(search).toBeFocused()
  expect(snapshots).toBe(2)
  await search.press('Escape')
  await expect(search).toHaveValue('')
  await table.getByText('10.13.41.40:8080', { exact: true }).scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('published-addresses.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await table.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})

test('Ops keeps the filtered grid through a restart and recovers without a reload', async ({ page }) => {
  let outage = false
  let revoked = false
  const failed = new Set()
  const recovered = new Set()
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const endpoint = path.split('/').at(-1)
    if (path.includes('/ad/') && ['Engines', 'State', 'Live'].includes(endpoint)) {
      if (revoked && endpoint === 'Live') return route.fulfill({ status: 403, json: { title: 'Forbidden' } })
      if (outage || (revoked && endpoint === 'State')) {
        failed.add(endpoint)
        return route.fulfill({ status: 503, json: { title: 'Restarting' } })
      }
      if (failed.has(endpoint)) recovered.add(endpoint)
    }
    const response = path.includes('/ad/') ? operations(path, request.method()) : readiness(path, request.method())
    await route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const search = page.getByRole('searchbox', { name: 'Team name' })
  const row = page.getByRole('row').filter({ hasText: 'Stargazers' })
  const refresh = page.getByRole('button', { name: 'Refresh', exact: true })
  const stale = page.getByText('Status could not be refreshed', { exact: true })
  await search.fill('Stargaz')
  await expect(row).toBeVisible()
  outage = true
  await refresh.click()
  await expect.poll(() => failed.size).toBe(3)
  await expect(stale).toBeVisible()
  await expect(row).toBeVisible()
  await expect(search).toHaveValue('Stargaz')
  outage = false
  await expect.poll(() => recovered.size).toBe(3)
  await expect(stale).toHaveCount(0)
  await expect(row).toBeVisible()
  await expect(search).toHaveValue('Stargaz')
  revoked = true
  await refresh.click()
  await expect(page.locator('[data-ad-error]')).toBeVisible()
  await expect(row).toHaveCount(0)
})

test('Ops reset jobs follow completion, survive reopening and hide revoked history', async ({ page }, info) => {
  let status = 'Running'
  let requests = 0
  let revokeOlder = false
  const id = 'acb0b38e-9efa-41bf-8609-1e9d26a6bfa3'
  await page.route('**/api/**', async route => {
    const request = route.request()
    const { pathname: path, searchParams } = new URL(request.url())
    if (path.endsWith('/ad/ResetJobs')) {
      requests++
      const older = searchParams.get('skip') === '50'
      if (older && revokeOlder) return route.fulfill({ status: 403, json: { title: 'Forbidden' } })
      return route.fulfill({ json: { hasMore: !older, jobs: [{
        id, team: older ? 'Previous team' : 'QA 10', challenge: 'Notes',
        status: older ? 'Failed' : status, createdAtUtc: 1780000000000,
        finishedAtUtc: older || status === 'Succeeded' ? 1780000005000 : null,
      }] } })
    }
    const response = path.includes('/ad/') ? operations(path, request.method()) : readiness(path, request.method())
    await route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const open = page.getByRole('button', { name: 'Reset jobs', exact: true })
  const dialog = page.getByRole('dialog', { name: 'Reset jobs' })
  await expect(open).toBeVisible()
  expect(requests).toBe(0)
  await open.click()
  await expect(dialog.getByText('Running')).toBeVisible()
  const search = dialog.getByRole('searchbox')
  await search.fill('missing')
  await expect(dialog.getByText(/No matching resets/)).toBeVisible()
  await search.fill('QA 10')
  status = 'Succeeded'
  await expect(dialog.getByText('Succeeded')).toBeVisible()
  await expect(dialog.getByText(/^Finished /)).toBeVisible()
  await expect(search).toHaveValue('QA 10')
  await search.fill('')
  await page.screenshot({ path: info.outputPath('reset-history.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await dialog.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
  expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await dialog.getByRole('button', { name: 'Older' }).click()
  await expect(dialog.getByText('Failed')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await open.click()
  await expect(dialog.getByText(id)).toBeVisible()
  revokeOlder = true
  await dialog.getByRole('button', { name: 'Older' }).click()
  await expect(dialog.getByText(/Could not refresh/)).toBeVisible()
  await expect(dialog.getByText(id)).toHaveCount(0)
})

test('pending checks stay out of errors until a live verdict arrives', async ({ page }, info) => {
  let settled = false
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const response = path.includes('/ad/') ? operations(path, request.method()) : readiness(path, request.method())
    if (path.endsWith('/ad/State')) {
      const team = response.body.teams[0]
      response.body.teams = [{ ...team, services: team.services.map(service => ({
        ...service, lastCheckStatus: 'Checking', lastCheckId: null,
      })) }]
    }
    if (path.endsWith('/ad/Live') && settled) {
      response.body.services = ['Ok', 'InternalError', 'AdminReset'].map((lastCheckStatus, i) => ({
        adTeamServiceId: i + 1, lastCheckStatus, lastCheckId: 90 + i,
      }))
    }
    await route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const table = page.getByRole('table', { name: 'Attack-defense team service status' })
  const pending = table.getByRole('button', { name: 'Checking…', exact: true })
  await expect(pending).toHaveCount(3)
  await expect(pending.first()).toBeDisabled()
  await expect(table.getByText('Checker error', { exact: true })).toHaveCount(0)
  const summary = page.getByText('Checker error', { exact: true }).first().locator('..')
  await expect(summary).toHaveText('0Checker error')
  await pending.first().scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('checking.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await table.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  settled = true
  await expect(pending).toHaveCount(0, { timeout: 16000 })
  await expect(table.getByText('Ok', { exact: true })).toHaveCount(1)
  await expect(table.getByText('SLA exempt', { exact: true })).toHaveCount(1)
  await expect(table.getByRole('button', { name: /Override SLA verdict.*SLA exempt/ })).toBeEnabled()
  await expect(table.getByText('Checker error', { exact: true })).toHaveCount(1)
  await expect(table.getByRole('button', { name: /Override SLA verdict.*InternalError/ })).toBeEnabled()
  await expect(summary).toHaveText('1Checker error')
})

test.afterAll(async () => { await server?.close() })

test('Ensure containers reports final counts and links to image preflight', async ({ page }, info) => {
  const results = [{ launched: 0, failures: 3 }, { launched: 1, failures: 2 }, { launched: 3, failures: 0 }]
  let attempts = 0
  await page.route('**/api/**', async route => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path === '/api/edit/games/19/ad/EnsureContainers' && request.method() === 'POST') {
      return route.fulfill({ status: 202, json: { id: 'test-job', status: 'Queued' } })
    }
    if (path === '/api/edit/jobs/test-job') {
      return route.fulfill({ json: { id: 'test-job', status: 'Succeeded', result: results[attempts++] } })
    }
    const response = path.includes('/ad/') ? operations(path, request.method()) : readiness(path, request.method())
    return route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/adops')
  const ensure = page.getByRole('button', { name: 'Ensure containers' })
  const alert = page.getByRole('alert').filter({ hasText: /launched, \d+ failed/ })
  await ensure.press('Enter')
  await expect(ensure).toBeDisabled()
  await expect(alert).toContainText('Container launch failed')
  await expect(alert).toContainText('0 launched, 3 failed.')
  await expect(page.getByText('Container reconcile queued')).toHaveCount(0)
  await page.getByRole('button', { name: 'Refresh', exact: true }).click()
  await expect(alert).toBeVisible()
  await alert.scrollIntoViewIfNeeded()
  await page.screenshot({ path: info.outputPath('launch-failed.png') })
  await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
  expect(await alert.evaluate(async el => (await window.axe.run(el, {
    runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
  })).violations.map(v => v.id))).toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  await alert.getByRole('link', { name: 'Open image preflight' }).press('Enter')
  const heading = page.getByRole('heading', { name: 'Image preflight' })
  await expect(heading).toBeFocused()
  await expect(heading).toBeInViewport()
  await page.goBack()
  await ensure.click()
  await expect(alert).toContainText('Some containers failed to start')
  await expect(alert).toContainText('1 launched, 2 failed.')
  await ensure.click()
  await expect(page.getByText('3 containers launched.')).toBeVisible()
  await expect(alert).toHaveCount(0)
  expect(attempts).toBe(3)
})

test('organizer navigation and empty states keep the event in scope', async ({ page }, info) => {
  const root = server.origin + '/admin/games/19/'
  const grading = gradingFixture()
  const writes = []
  const team = { id: 23, teamId: 1, teamName: 'Blue team', registeredMemberCount: 1, teamMemberCount: 2, status: 'Accepted' }
  const members = [
    { userId: '1', userName: 'sasha', email: 'sasha@example.test', isCaptain: true, isRegistered: true },
    {
      userId: '2', userName: 'quinn', realName: 'Quinn Wilson', stdNumber: '2026-128',
      email: 'verylongemailaddressforwrapping@example.test', phone: '+1 202 555 0101', isCaptain: false, isRegistered: false,
    },
  ]
  let empty = true
  const scheme = info.project.name === 'compact' ? 'light' : 'dark'
  await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: scheme })
  await page.addInitScript(value => {
    localStorage.setItem('mantine-color-scheme-value', value)
    if (value === 'light') localStorage.setItem('custom-theme', '#e33f3d')
  }, scheme)
  await page.route('**/api/**', async route => {
    const req = route.request()
    const path = new URL(req.url()).pathname
    if (req.method() !== 'GET') {
      writes.push(path)
      return route.fulfill({ status: 405 })
    }
    if (path === '/api/game/19/participations/page') return route.fulfill({ json: { total: 1, data: [team] } })
    if (path === '/api/game/19/participations/23') return route.fulfill({ json: { ...team, members } })
    if (path === '/api/edit/games/19/divisions') return route.fulfill({ json: [] })
    const response = path.includes('/ad/') ? operations(path, 'GET', 'empty')
      : path.endsWith('/grading') ? grading(path) : readiness(path)
    if (path.endsWith('/grading') && empty) response.body = { ...response.body, teams: [] }
    return route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
  })

  const audit = async label => {
    await expect(page.locator('html')).toHaveAttribute('data-mantine-color-scheme', scheme)
    const workspace = page.locator('[data-admin-workspace]')
    await expect(workspace.getByRole('heading', { level: 1 })).toHaveCount(1)
    await page.evaluate(() => document.fonts.ready)
    await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
    const violations = await workspace.evaluate(async el => (await window.axe.run(el, {
      runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
    })).violations.map(v => [v.id, v.nodes.slice(0, 3).map(n => [n.target, n.failureSummary])]))
    expect.soft(violations, label).toEqual([])
    expect.soft(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), label).toBeLessThanOrEqual(0)
    await page.screenshot({ path: info.outputPath(label + '.png') })
    if (info.project.name === 'compact') {
      for (const [width, height] of [[390, 844], [768, 1024], [320, 568]]) {
        await page.setViewportSize({ width, height })
        expect.soft(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), label + width).toBeLessThanOrEqual(0)
      }
    }
  }

  await page.goto(root + 'setup')
  await expect(page.getByText(/3 of 3 enabled/)).toBeVisible()
  await expect(page.getByRole('link', { name: 'Manage challenges' })).toHaveAttribute('href', '/admin/games/19/challenges')
  await audit('setup')
  await page.getByRole('link', { name: 'Check game readiness' }).press('Enter')
  const checks = page.locator('[data-readiness-check]')
  await expect(checks).toHaveCount(5)
  const unresolved = page.getByRole('switch', { name: /Show only unresolved checks/ })
  await unresolved.press('Space')
  await expect(checks).toHaveCount(2)
  await unresolved.press('Space')
  await expect(checks).toHaveCount(5)
  await audit('readiness')
  await page.locator('[data-readiness-check="writeup"] a').press('Enter')
  await expect(page.locator('#game-info-tab-writeups')).toHaveAttribute('aria-selected', 'true')
  await expect(page.locator('#game-info-tab-writeups')).toBeVisible()
  const eventPage = page.getByRole('tab', { name: 'Event page' })
  const summary = page.getByRole('textbox', { name: 'Summary' })
  const instructions = page.getByRole('textbox', { name: 'Writeup Instructions' })
  await expect(instructions).toBeVisible()
  await expect(summary).toHaveCount(0)
  await audit('writeup-settings')
  await page.locator('#game-info-tab-writeups').press('ArrowLeft')
  await expect(eventPage).toBeFocused()
  await expect(summary).toBeVisible()
  await expect(page.getByRole('textbox', { name: 'Description' })).toBeVisible()
  await expect(page.getByText('Poster', { exact: true })).toBeVisible()
  await expect(instructions).toHaveCount(0)
  await audit('event-page')
  await eventPage.press('ArrowLeft')
  await expect(page.getByRole('heading', { name: 'Teams and participation' })).toBeVisible()
  await audit('info')
  const title = page.getByRole('textbox', { name: /^Title/ })
  const original = await title.inputValue()
  const save = page.getByRole('button', { name: 'Save Changes' })
  await expect(save).toHaveCount(0)
  await title.fill(original + ' draft')
  await expect(save).toBeVisible()
  await page.locator('#game-info-tab-general').press('ArrowRight')
  await expect(eventPage).toBeFocused()
  const originalSummary = await summary.inputValue()
  await summary.fill('Event preview')
  await eventPage.press('ArrowRight')
  const writeups = page.locator('#game-info-tab-writeups')
  await expect(writeups).toHaveAttribute('aria-selected', 'true')
  await expect(writeups).toBeFocused()
  await expect(save).toBeVisible()
  const originalInstructions = await instructions.inputValue()
  await instructions.fill('Submit a PDF')
  await writeups.press('ArrowLeft')
  await expect(summary).toHaveValue('Event preview')
  await eventPage.press('ArrowRight')
  await expect(instructions).toHaveValue('Submit a PDF')
  await instructions.fill(originalInstructions)
  await writeups.press('ArrowLeft')
  await expect(summary).toHaveValue('Event preview')
  await summary.fill(originalSummary)
  await eventPage.press('ArrowLeft')
  await expect(page.locator('#game-info-tab-general')).toHaveAttribute('aria-selected', 'true')
  await expect(title).toHaveValue(original + ' draft')
  await title.fill(original)
  await expect(save).toHaveCount(0)
  const actions = page.getByRole('button', { name: 'Event actions' })
  await actions.press('Enter')
  await expect(page.getByRole('menuitem', { name: 'Export Game' })).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(actions).toBeFocused()

  for (const route of ['writeups', 'adops']) {
    await page.goto(root + route)
    await expect(page.getByRole('link', { name: 'Review teams' })).toHaveAttribute('href', '/admin/games/19/review')
    await expect(page.locator('[data-ad-search]')).toHaveCount(0)
    await expect(page.getByText('Team to review')).toHaveCount(0)
    await audit(route)
  }
  await page.goto(root + 'review')
  await expect(page.getByText('1 matching team', { exact: true })).toBeVisible()
  await page.getByRole('button', { name: /Blue team/ }).press('Enter')
  const roster = page.getByRole('region', { name: 'Blue team roster' })
  await expect(roster.getByText('sasha', { exact: true })).toBeVisible()
  await expect(roster.getByText('Captain')).toBeVisible()
  await expect(roster.getByText('Joined', { exact: true })).toBeVisible()
  await expect(roster.getByText('Not Registered')).toBeVisible()
  await expect(roster.getByText('Empty')).toHaveCount(0)
  await expect(roster.getByRole('textbox')).toHaveCount(0)
  for (const value of ['Quinn Wilson', members[1].email, members[1].phone, members[1].stdNumber]) {
    await expect(roster).toContainText(value)
  }
  expect(await roster.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
  await audit('review')
  empty = false
  await page.goto(root + 'writeups')
  await expect(page.getByText(/Writeups received from 1 of 4/)).toBeVisible()
  await page.getByRole('tab', { name: 'Projected scoreboard' }).press('Enter')
  await expect(page.getByRole('tabpanel', { name: 'Projected scoreboard' })).toBeVisible()
  await page.getByRole('link', { name: 'Writeup settings' }).press('Enter')
  await expect(page.locator('#game-info-tab-writeups')).toHaveAttribute('aria-selected', 'true')

  await page.goto(root + 'challenges/74#challenge-details')
  await expect(page.locator('#challenge-details')).toBeFocused()
  await expect(page.locator('a[href="#challenge-details"], a[href="#challenge-scoring"]')).toHaveCount(0)
  await page.locator('#challenge-scoring').scrollIntoViewIfNeeded()
  await expect(page.locator('#challenge-scoring')).toBeInViewport()
  await expect(page).toHaveURL(root + 'challenges/74#challenge-details')
  await page.goto(root + 'challenges/74#challenge-scoring')
  await expect(page.locator('#challenge-scoring')).toBeFocused()
  await expect(page).toHaveURL(root + 'challenges/74#challenge-scoring')
  await page.goBack()
  await expect(page.locator('#challenge-details')).toBeFocused()
  await audit('challenge')
  const challengeTitle = page.getByRole('textbox', { name: /^Title/ })
  const previousTitle = await challengeTitle.inputValue()
  await challengeTitle.fill('Draft challenge')
  await page.locator('#challenge-scoring').scrollIntoViewIfNeeded()
  await expect(challengeTitle).toHaveValue('Draft challenge')
  await challengeTitle.fill(previousTitle)
  expect(writes).toEqual([])
})
