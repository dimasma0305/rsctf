import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

let server
test.beforeAll(async () => { server = await serveAccountBuild(resolve(repositoryRoot, 'web/build')) })
test.afterAll(async () => { await server?.close() })

// Only synthetic data. Both finals manifests omit the recent-flag SSH gate.
// Cover the explicit false returned by current imports and the older absent field.
for (const { title, keyExists, settings } of [
  { title: 'Ling sat set', keyExists: false, settings: { sshRequiresFlag: false } },
  { title: 'Salad Signer', keyExists: true, settings: {} },
]) {
  test(`${title} offers ordinary A&D scoring without SSH proof prompts`, async ({ page }) => {
    const game = createCompetitionFixture()
    const challenge = { title, type: 'AttackDefense', adSelfHosted: false }
    Object.assign(game.challenges[0], challenge)
    Object.assign(game.responses['/api/game/901/challenges/9001'], challenge)
    const service = {
      adTeamServiceId: 91, challengeId: 9001, deliveryState: 'Managed', selfHosted: false,
      zipPatchEnabled: false, containerIp: '192.0.2.7', containerPort: 8080, ...settings,
    }
    let scoringPaused = false
    const submissions = []
    let finishRequest
    const pending = new Promise(resolveRequest => { finishRequest = resolveRequest })
    await page.route('**/api/**', async route => {
      const request = route.request()
      const url = new URL(request.url())
      const path = url.pathname.toLowerCase()
      if (path === '/api/game/901/ad/state') return route.fulfill({ json: {
        flagsReady: true, currentRound: 7, services: [service], scoringPaused,
        roundStartedAt: Date.now() - 1000, roundEndsAt: Date.now() + 59000,
      } })
      if (path === '/api/game/901/ad/ssh/key') return route.fulfill({ json: {
        exists: keyExists, jumpHost: '192.0.2.1:2222', platformGenerated: false,
      } })
      if (path === '/api/game/901/ad/submit') {
        const index = submissions.push(request.postDataJSON()) - 1
        if (index === 0) await pending
        const status = ['wrong', 'accepted', 'duplicate'][index]
        return route.fulfill({ json: { acceptedCount: Number(status === 'accepted'), results: [{ status }] } })
      }
      const result = game.fixture(url.pathname + url.search, request.method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
    })
    await page.goto(server.origin + '/games/901/challenges#9001')
    const input = page.locator('form input[type=password]').filter({ visible: true })
    const submit = page.getByRole('button', { name: 'Submit flag', exact: true })
    const feedback = page.locator('form + [role="status"]')
    await expect(input).toBeVisible()
    await expect(page.getByText(/SSH locked|SSH unlocked|SSH requires a team key|own service to unlock SSH/)).toHaveCount(0)
    await expect(submit).toBeDisabled()
    await input.fill('synthetic-incorrect')
    await input.press('Enter')
    try {
      await expect(input).not.toBeEditable()
      await expect(input).toBeFocused()
      await expect(submit).toBeDisabled()
      await input.press('Enter')
    } finally {
      finishRequest()
    }
    await expect(feedback).toHaveText('Flag not recognized. Check the value and try again.')
    await expect(input).toBeFocused()
    await expect(input).toBeEditable()
    expect(submissions).toHaveLength(1)
    await expect(input).toHaveValue('synthetic-incorrect')
    await input.fill('synthetic-accepted')
    await submit.click()
    await expect(feedback).toHaveText('Flag accepted')
    await expect(input).toHaveValue('')
    await input.fill('synthetic-accepted')
    await input.press('Enter')
    await expect(feedback).toHaveText('Your team already submitted this flag.')
    await expect(page.getByText(/Checking SSH access for this challenge|Flag proof expires/)).toHaveCount(0)

    scoringPaused = true
    await page.reload()
    await input.fill('synthetic-paused')
    await expect(submit).toBeDisabled()
    await input.press('Enter')
    expect(submissions).toEqual([
      { flags: ['synthetic-incorrect'] },
      { flags: ['synthetic-accepted'] },
      { flags: ['synthetic-accepted'] },
    ])
  })
}
