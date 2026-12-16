import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { createCompetitionFixture } from '../../tests/visual/competition-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

test('six player tabs recover solver history after repeated throttling without reloading', async ({ context }) => {
  const server = await serveAccountBuild(resolve(repositoryRoot, 'web/build'))
  const game = createCompetitionFixture()
  const services = game.challenges.slice(0, 3).map((challenge, i) => {
    challenge.type = 'AttackDefense'
    Object.assign(game.responses['/api/game/901/challenges/' + challenge.id], {
      type: challenge.type, adSelfHosted: false,
    })
    return {
      adTeamServiceId: 91 + i, challengeId: challenge.id, canReset: true, zipPatchEnabled: true,
      deliveryState: 'Managed', containerIp: '10.13.40.' + (8 + i), containerPort: 8080,
    }
  })
  const pages = await Promise.all(Array.from({ length: 6 }, () => context.newPage()))
  const solverReads = new Map()
  let sshReads = 0
  try {
    await context.route('**/*', async route => {
      const request = route.request()
      const url = new URL(request.url())
      if (url.origin !== server.origin) return route.abort()
      const path = url.pathname.toLowerCase()
      if (!path.startsWith('/api/') && !path.startsWith('/hub')) return route.continue()
      if (path.endsWith('/ad/ssh/key')) sshReads++
      if (path.endsWith('/solvers/page')) {
        const tab = request.frame().page()
        const count = (solverReads.get(tab) ?? 0) + 1
        solverReads.set(tab, count)
        if (count <= 3) return route.fulfill({ status: 429, headers: { 'Retry-After': '2' }, json: {} })
        return route.fulfill({ json: {
          data: [{ teamName: 'Recovered team', type: 'Normal', time: game.now }], total: 1, nextSkip: null,
        } })
      }
      if (path.endsWith('/ad/state')) return route.fulfill({ json: { flagsReady: true, currentRound: 1, services } })
      if (path.endsWith('/patch-preview')) return route.fulfill({ json: {
        treeId: 'a'.repeat(64), archiveBytes: 512, zipPatchEnabled: true, patchUnlocked: true, allowStarterDownload: true,
      } })
      if (path.endsWith('/patch-activity')) return route.fulfill({ json: [] })
      const result = game.fixture(url.pathname + url.search, request.method())
      return route.fulfill({ status: result.status ?? 200, json: result.body ?? null })
    })
    await Promise.all(pages.map(async (tab, i) => {
      const service = services[i % services.length]
      await tab.goto(server.origin + '/games/901/challenges#' + service.challengeId)
      await expect(tab.getByText(/Too many requests/)).toBeVisible({ timeout: 30000 })
      await expect(tab.getByText(service.containerIp + ':8080', { exact: true })).toBeVisible()
      await expect(tab.getByText('Recovered team', { exact: true }).first()).toBeVisible({ timeout: 90000 })
      await expect(tab.getByText(/Too many requests/)).toHaveCount(0)
      expect(solverReads.get(tab)).toBe(4)
    }))
    expect(sshReads).toBe(0)
  } finally {
    await Promise.all(pages.map(tab => tab.close()))
    await server.close()
  }
})
