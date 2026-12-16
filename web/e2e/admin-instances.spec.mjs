import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { serveAccountBuild } from '../../tests/visual/account-access-fixtures.mjs'
import { fixture } from '../../tests/visual/admin-operations-fixtures.mjs'
import { repositoryRoot } from '../../tests/visual/route-catalog.mjs'

test('Instances lists hosted A&D runtimes without generic container actions or lease times', async ({ page }) => {
  const server = await serveAccountBuild(resolve(repositoryRoot, 'web/build'))
  const services = Array.from({ length: 36 }, (_, i) => ({
    adGameId: 19,
    adServiceId: i + 1,
    team: { id: Math.floor(i / 3) + 1, name: 'Team ' + (Math.floor(i / 3) + 1) },
    challenge: { id: i % 3 + 1, title: ['Notes', 'Vault', 'Committee'][i % 3], category: 'Web' },
    ownerKind: 'Team',
    containerId: i === 0 ? '0123456789abcdef'.repeat(4) : 'hosted-' + (i + 1),
    ip: '10.1.0.' + (i + 1),
    port: 8080,
    isProxy: false,
    runtimeStats: {
      availability: 'Available',
      cpuPercent: 12.5,
      memoryUsedBytes: 8 * 1024 ** 2,
      memoryLimitBytes: 128 * 1024 ** 2,
      netRxBytes: 4096,
      netTxBytes: 2048,
      sampledAt: Date.now(),
    },
  }))
  try {
    await page.route('**/api/**', async route => {
      const request = route.request()
      const url = new URL(request.url())
      if (request.method() === 'GET' && url.pathname === '/api/admin/instances') {
        const start = Number(url.searchParams.get('skip'))
        const data = services.slice(start, start + Number(url.searchParams.get('count')))
        return route.fulfill({ json: { total: services.length, length: data.length, data } })
      }
      if (url.pathname === '/api/admin/instances/filter-options') {
        return route.fulfill({ json: { total: 0, length: 0, data: [] } })
      }
      const response = fixture(url.pathname, request.method())
      return route.fulfill({ status: response.status ?? 200, json: response.body ?? null })
    })
    await page.goto(server.origin + '/admin/instances')
    const table = page.getByRole('table')
    const rows = table.locator('tbody tr')
    await expect(rows).toHaveCount(25)
    const first = rows.first()
    await expect(first.getByRole('textbox')).toHaveCount(0)
    await expect(first.getByRole('cell').nth(0)).toHaveText('Team 1')
    await expect(first.getByRole('cell').nth(1)).toContainText('Notes')
    await expect(first.getByRole('cell').nth(1)).toContainText('A&D')
    await expect(first).toContainText('12.5%')
    await expect(first.getByRole('cell').nth(4)).toContainText('8.00 MiB / 128.00 MiB')
    await expect(first.getByRole('cell').nth(5)).toContainText('↓ 4.00 KiB')
    await expect(first.getByRole('cell').nth(5)).toContainText('↑ 2.00 KiB')
    const id = first.getByRole('button', { name: /Container ID/ })
    await expect(id).toHaveText('0123456789ab…')
    await id.focus()
    await expect(page.getByRole('tooltip')).toHaveText(services[0].containerId)
    await expect(first.getByRole('button', { name: /10\.1\.0\.1:8080/ })).toBeVisible()
    await expect(page.getByRole('main').getByRole('link', { name: /Ops/ })).toHaveAttribute('href', '/admin/games/19/adops')
    await expect(first.getByRole('button')).toHaveCount(2)
    const total = page.locator('[aria-live="polite"]').filter({ hasText: /36\s+distributed instances in total/ })
    await expect(total).toBeVisible()
    await page.getByRole('button', { name: 'Next page' }).press('Enter')
    await expect(rows).toHaveCount(11)
    await expect(rows.last()).toContainText('hosted-36')
    await expect(rows.last().getByRole('cell').nth(0)).toHaveText('Team 12')

    // Hold the uncached request so a transient zero cannot pass between assertions.
    const toggle = page.getByRole('switch', { name: 'Live stats' })
    const pending = Promise.withResolvers()
    const release = Promise.withResolvers()
    await page.route('**/api/admin/instances?*', async route => {
      const query = new URL(route.request().url()).searchParams
      if (query.get('includeRuntimeStats') === 'false') {
        pending.resolve()
        await release.promise
      }
      await route.fallback()
    })
    try {
      await toggle.press('Space')
      await pending.promise
      await expect(toggle).not.toBeChecked()
      await expect(total).toBeVisible()
      await expect(rows).toHaveCount(11)
      await expect(rows.last()).toContainText('hosted-36')
      await expect(page.getByRole('button', { name: 'Previous page' })).toBeEnabled()
    } finally {
      release.resolve()
    }
    await toggle.press('Space')
    await expect(total).toBeVisible()
    await expect(rows.last()).toContainText('12.5%')
  } finally {
    await server.close()
  }
})
