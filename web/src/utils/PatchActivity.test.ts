import assert from 'node:assert/strict'
import test from 'node:test'
import { parsePatchActivity, patchSearch, validDelay } from './PatchActivity'

test('ZIP search accepts displayed tick labels and preserves team names', () => {
  assert.equal(patchSearch('  tICK  636 ', 'Tick'), '636')
  assert.equal(patchSearch('Ronde 24', 'Ronde'), '24')
  assert.equal(patchSearch('  rOuNd   636 ', 'Tick'), '636')
  assert.equal(patchSearch('Ronde 24', 'Tick', 'Ronde'), '24')
  assert.equal(patchSearch('Round 24', '回合', '回合'), '24')
  for (const query of ['636', 'Tick', 'Tick 12 QA', 'Round Table 2', 'Round 4 QA', 'Tickers 12', 'ZIP QA 10']) {
    assert.equal(patchSearch(query, 'Tick'), query)
  }
})

test('team activity accepts bounded pages and preserves disabled and anonymous policies', () => {
  const page = { delayTicks: 3, challenge: 'Field Notes', next: null,
    items: [{ teamName: 'Owls', tick: 7, deployments: 1 }] }
  for (const item of [page, null, [], [{ round: 2, deployments: 0 }]]) assert.deepEqual(parsePatchActivity(item), item)
  const id = '00000000-0000-4000-8000-000000000001'
  const withZips = (zips: unknown) => ({ ...page, items: [{ ...page.items[0], zips }] })
  assert.deepEqual(parsePatchActivity(withZips([id])), withZips([id]))
  const hidden = { ...page, shareDeployedZips: false }
  assert.deepEqual(parsePatchActivity(hidden), hidden)
  assert.throws(() => parsePatchActivity({ ...withZips([id]), shareDeployedZips: false }))
  assert.throws(() => parsePatchActivity({ ...page, shareDeployedZips: 'false' }))
  for (const invalid of [id, [id, id], ['../source.zip'], [null], [id, id.replace(/1$/, '2')]]) {
    assert.throws(() => parsePatchActivity(withZips(invalid)))
  }
  for (const ticks of [null, 0, -1, 0.5, '2', 10001]) assert.equal(validDelay(ticks), false)
  for (const item of [{ ...page, next: { afterTick: 7 } }, { ...page, items: Array(21).fill(page.items[0]) },
    { ...page, delayTicks: 0 }, { ...page, items: [{ ...page.items[0], deployments: -1 }] }]) {
    assert.throws(() => parsePatchActivity(item))
  }
})
