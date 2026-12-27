import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture as adminFixture } from '../../tests/visual/admin-navigation-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.use({ reducedMotion: 'reduce' })
test.beforeAll(async () => {
  server = await serveAccountBuild(resolve(repositoryRoot, 'web/build'))
})
test.afterAll(async () => {
  await server?.close()
})

for (const required of [2, 3]) {
  test(`${required} required flags retain progress after reopen and recognize only full completion`, async ({
    page,
  }, testInfo) => {
    const game = createCompetitionFixture()
    const detailPath = '/api/game/901/challenges/9001'
    const detail = game.responses[detailPath]
    Object.assign(detail, { flagSolveMode: 'Required', flagProgress: { completed: 0, required } })
    const submitted = new Set()
    const verdicts = new Map()
    let sequence = 0
    await page.addInitScript((userId) => {
      localStorage.setItem('language', JSON.stringify('en-US'))
      localStorage.setItem(
        'rsctf-player-guide:' + userId,
        JSON.stringify({ interactiveEnabled: false, completedVersion: 5, seenFeatures: [] })
      )
    }, game.profile.userId)
    await page.route('**/*', async (route) => {
      const request = route.request()
      const url = new URL(request.url())
      if (url.origin !== server.origin) return route.abort()
      const path = url.pathname.toLowerCase()
      if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
      if (request.method() === 'POST' && path === detailPath) {
        const answer = request.postDataJSON().flag
        if (/^fixture\{phase_[123]\}$/.test(answer)) submitted.add(answer)
        detail.flagProgress = { completed: submitted.size, required }
        sequence++
        verdicts.set(sequence, submitted.size === required ? 'Accepted' : 'Partial')
        return route.fulfill({ json: sequence })
      }
      if (path.startsWith(detailPath + '/status/'))
        return route.fulfill({ json: verdicts.get(Number(path.split('/').at(-1))) })
      const result = game.fixture(url.href, request.method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
    })
    const open = () => page.goto(server.origin + '/games/901/challenges#9001')
    const submit = async (phase) => {
      await page.getByRole('textbox', { name: 'Flag', exact: true }).fill(`fixture{phase_${phase}}`)
      await page.getByRole('button', { name: 'Submit Flag', exact: true }).click()
      await expect(page.getByRole('heading', { name: 'Flag Accepted' })).toBeVisible()
      await page.getByRole('button', { name: 'Back to challenge', exact: true }).click()
    }
    await open()
    await expect(page.getByText(`0/${required} flags completed.`, { exact: false })).toBeVisible()
    await submit(1)
    await expect(page.getByText(`1/${required} flags completed.`, { exact: false })).toBeVisible()
    await submit(1)
    await expect(page.getByText(`1/${required} flags completed.`, { exact: false })).toBeVisible()
    await page.getByRole('button', { name: 'Close', exact: true }).click()
    await expect(page.getByRole('dialog')).toBeHidden()
    await page.getByRole('searchbox', { name: 'Find a challenge', exact: true }).fill('Ret2win')
    await page.getByRole('link', { name: /Ret2win/ }).click()
    await expect(page.getByText(`1/${required} flags completed.`, { exact: false })).toBeVisible()
    await expect(page.getByRole('textbox', { name: 'Flag', exact: true })).toBeEnabled()
    await page.addScriptTag({ path: resolve(repositoryRoot, 'web/node_modules/axe-core/axe.min.js') })
    const issues = await page.getByRole('dialog').evaluate(async (element) =>
      (
        await window.axe.run(element, {
          runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
        })
      ).violations.map((issue) => ({ id: issue.id, nodes: issue.nodes.map((node) => node.target) }))
    )
    expect(issues).toEqual([])
    await page.screenshot({ path: testInfo.outputPath('partial-progress.png'), fullPage: true })
    for (let phase = 2; phase <= required; phase++) await submit(phase)
    await expect(page.getByText(`${required}/${required} flags completed.`, { exact: false })).toBeVisible()
    await expect(page.getByRole('textbox', { name: 'Flag', exact: true })).toBeDisabled()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
  })
}

test('organizer opts out of inherited blood bonuses and saves Required before play starts', async ({
  page,
}, testInfo) => {
  const path = '/api/edit/games/19/challenges/74'
  let started = false
  let saved
  let detail = {
    ...adminFixture(path).body,
    originalScore: 500,
    scoreCurve: 'Standard',
    flagSolveMode: 'Any',
    variantMode: 'Disabled',
  }
  delete detail.disableBloodBonus
  await page.addInitScript(() => localStorage.setItem('language', JSON.stringify('en-US')))
  await page.route('**/*', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== server.origin) return route.abort()
    if (!url.pathname.toLowerCase().startsWith('/api/') && !url.pathname.startsWith('/hub')) return route.continue()
    if (url.pathname.toLowerCase() === path) {
      if (request.method() === 'PUT') {
        saved = request.postDataJSON()
        detail = { ...detail, ...saved, revision: 2 }
      }
      return route.fulfill({ json: detail })
    }
    const result = adminFixture(url.href, request.method())
    if (url.pathname === '/api/edit/games/19') {
      // Keep event boundaries on the server clock. Deliberate skew catches
      // accidental wall-clock comparisons without waiting through a long suite.
      const serverTime = Date.now() - 7200000
      result.body = {
        ...result.body,
        serverTime,
        ...(started ? { bloodBonus: (50 << 20) | (30 << 10) | 10 } : {}),
        start: serverTime + (started ? -60000 : 3600000),
        end: serverTime + 7200000,
      }
    }
    return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
  })
  await page.goto(server.origin + '/admin/games/19/challenges/74#challenge-scoring')
  const bonus = page.getByRole('switch', { name: /Use event blood bonuses/ })
  await expect(bonus).toBeChecked()
  await expect(bonus).toHaveAccessibleName(/0% \/ 0% \/ 0%/)
  await bonus.press('Space')
  await expect(bonus).not.toBeChecked()
  const mode = page.getByRole('combobox', { name: 'Flag completion', exact: true })
  await expect(mode).toHaveValue('Any flag — full credit')
  await mode.focus()
  await mode.press('ArrowDown')
  await mode.press('ArrowDown')
  await mode.press('Enter')
  await expect(mode).toHaveValue('All flags — partial credit per flag')
  await page.getByRole('button', { name: 'Save Changes', exact: true }).last().click()
  await expect.poll(() => saved?.flagSolveMode).toBe('Required')
  expect(saved.disableBloodBonus).toBe(true)
  await expect(page.getByText('All changes saved.', { exact: true })).toBeVisible()
  await page.screenshot({ path: testInfo.outputPath('organizer-required.png'), fullPage: true })
  started = true
  await page.reload()
  await expect(mode).toBeDisabled()
  await expect(bonus).toHaveAccessibleName(/5% \/ 3% \/ 1%/)
  await expect(bonus).not.toBeChecked()
})
