// One fixed exporter contract for Node and k6. No raw scrape text in errors.
const kinds = ['AdReset', 'AdReconcile', 'ChallengeBuild', 'BuildBatch', 'WorkloadRollout',
  'ImagePreflight', 'VariantGeneration', 'SecurityDerivation', 'AdRollback', 'AdActivate',
  'CompetitionResume']
const jobCounters = ['control_job_reclaimed_total', 'control_job_retry_succeeded_total',
  'control_job_retry_failed_total']
const jobGauges = ['control_jobs_queued', 'control_jobs_running', 'control_jobs_expired_leases',
  'control_jobs_oldest_queued_seconds']
const timings = ['cache_read', 'cache_l2_read', 'checker_scheduling_delay', 'checker_execution',
  'scoreboard_rebuild', 'transaction_acquire', 'control_job_queue_delay', 'control_job_execution',
  'network_apply_wait']
const bounds = ['0.00001', '0.0001', '0.001', '0.005', '0.01', '0.025', '0.05',
  '0.1', '0.25', '0.5', '1', '5', '30', '+Inf']
const names = new Set([
  'telemetry_dropped_total', 'telemetry_captured_total', 'http_client_errors_total',
  'cache_l1_hits_total', 'cache_l1_misses_total', 'cache_l2_hits_total', 'cache_l2_misses_total',
  'asset_gate_hits_total', 'asset_gate_queries_total', 'asset_gate_unavailable_total', 'asset_storage_reads_total',
  'checker_started_total', 'checker_completed_total', 'checker_timed_out_total', 'checker_no_runway_total',
  'control_job_started_total', 'control_job_failed_total', 'control_job_succeeded_total',
  'network_acknowledged_total', 'network_notify_errors_total', 'network_listener_errors_total',
  'network_reconnects_total', 'network_recovered_total', 'network_reconcile_errors_total',
  'network_wait_timeouts_total', 'database_pool_connections', 'database_pool_idle',
  'network_pending_generations', 'network_latest_pending_age_seconds', 'worker_certificates_expired',
  'worker_certificates_expiring_7_days', 'worker_certificates_expiring_30_days',
  'durable_metrics_sample_timestamp_seconds', 'durable_metrics_sample_errors_total',
  'network_owner_lease_valid', 'network_owner_confirmation_age_seconds',
  'network_owner_confirmation_timestamp_seconds', 'network_owner_proof_lifetime_seconds',
  'network_owner_probe_seconds',
])
for (const kind of kinds) {
  for (const name of [...jobCounters, ...jobGauges]) names.add(name + '{kind="' + kind + '"}')
}
for (const name of timings) {
  for (const le of bounds) names.add(name + '_seconds_bucket{le="' + le + '"}')
  names.add(name + '_seconds_count')
  names.add(name + '_seconds_sum')
}
export const seriesNames = Array.from(names)

export function readMetrics(body) {
  if (!body || body.length >= 24000) return null
  const values = new Map()
  for (const line of body.split('\n')) {
    if (!line || line.startsWith('# TYPE rsctf_')) continue
    const split = line.indexOf(' ')
    if (split < 7 || !line.startsWith('rsctf_')) return null
    const key = line.slice(6, split)
    const value = line.slice(split + 1)
    if (!names.has(key) || values.has(key) || !value || value.trim() !== value ||
      !Number.isFinite(Number(value)) || Number(value) < 0) return null
    values.set(key, Number(value))
  }
  if (values.size !== names.size) return null
  for (const name of timings) {
    let previous = 0
    for (const le of bounds) {
      const count = values.get(name + '_seconds_bucket{le="' + le + '"}')
      if (count < previous) return null
      previous = count
    }
    if (values.get(name + '_seconds_count') !== previous) return null
  }
  return values
}

// Process counters must be differenced on each target before combining them.
// Durable gauges are repeated observations of a single installation.
export function recoverySnapshot(samples, prior) {
  const max = key => Math.max(...samples.map(sample => sample.get(key)))
  const delta = key => samples.reduce((sum, sample, index) => {
    const now = sample.get(key)
    const old = prior[index].get(key)
    return sum + (now >= old ? now - old : now)
  }, 0)
  const jobs = name => kinds.reduce((total, kind) => total + delta(name + '{kind="' + kind + '"}'), 0)
  return {
    owners: samples.reduce((sum, sample) => sum + sample.get('network_owner_lease_valid'), 0),
    pending: max('network_pending_generations'),
    latestPendingSeconds: max('network_latest_pending_age_seconds'),
    expired: kinds.reduce((sum, kind) => sum + max('control_jobs_expired_leases{kind="' + kind + '"}'), 0),
    reclaimed: jobs(jobCounters[0]), succeeded: jobs(jobCounters[1]), failed: jobs(jobCounters[2]),
    recovered: delta('network_recovered_total'), timeouts: delta('network_wait_timeouts_total'),
    sampleErrors: delta('durable_metrics_sample_errors_total'),
  }
}
