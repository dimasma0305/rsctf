import assert from 'node:assert/strict'
import test from 'node:test'
import { readMetrics, recoverySnapshot, seriesNames } from '../metrics-contract.js'

const exposition = seriesNames.map(name => 'rsctf_' + name + ' 0\n').join('')

test('bounded exporter contract rejects dynamic labels, missing, duplicate and invalid samples', () => {
  assert.equal(seriesNames.length, 260)
  const values = readMetrics(exposition)
  assert.equal(values.size, 260)
  assert.deepEqual(seriesNames.filter(name => name.startsWith('asset_')).sort(), [
    'asset_gate_hits_total', 'asset_gate_queries_total', 'asset_gate_unavailable_total', 'asset_storage_reads_total',
  ])
  for (const kind of ['AdActivate', 'AdRollback', 'CompetitionResume']) {
    assert.equal(values.get('control_job_retry_succeeded_total{kind="' + kind + '"}'), 0)
  }
  for (const body of [
    exposition.replace('AdReset', 'unexpected'),
    exposition.replace('asset_gate_hits_total', 'asset_gate_hits_total{hash="unbounded"}'),
    exposition.replace('rsctf_asset_gate_queries_total 0\n', ''),
    exposition.replace('rsctf_network_acknowledged_total 0\n', ''),
    exposition + 'rsctf_network_acknowledged_total 1\n',
    exposition.replace('rsctf_network_acknowledged_total 0', 'rsctf_network_acknowledged_total NaN'),
    exposition.replace('network_apply_wait_seconds_count 0', 'network_apply_wait_seconds_count 1'),
    exposition.replace('network_apply_wait_seconds_bucket{le="1"} 0', 'network_apply_wait_seconds_bucket{le="1"} 3'),
  ]) assert.equal(readMetrics(body), null)
})

test('aggregate process deltas across resets and use maximum for sampled installation state', () => {
  const counter = 'control_job_retry_succeeded_total{kind="CompetitionResume"}'
  const expired = 'control_jobs_expired_leases{kind="AdReset"}'
  const prior = [readMetrics(exposition).set(counter, 15), readMetrics(exposition).set(counter, 5)]
  const samples = [
    readMetrics(exposition).set(counter, 1).set(expired, 3).set('network_pending_generations', 4),
    readMetrics(exposition).set(counter, 8).set(expired, 3).set('network_pending_generations', 5)
      .set('network_owner_lease_valid', 1).set('network_recovered_total', 3),
  ]
  const total = recoverySnapshot(samples, prior)
  assert.equal(total.succeeded, 4)
  assert.equal(total.expired, 3)
  assert.equal(total.pending, 5)
  assert.equal(total.owners, 1)
  assert.equal(total.recovered, 3)
})
