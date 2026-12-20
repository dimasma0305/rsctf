// Loaded only by worker-plane-local after it has created the project and
// pinned all API, Docker and PostgreSQL endpoints to its disposable stack.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { setTimeout as pause } from 'node:timers/promises';
import { api, waitForControlJob } from '../applib.mjs';
import { sql, TARGET } from '../lib.mjs';
import {
  auditWorkerContinuity, parseContainerInfo, parseWorkerHandle, workloadShape,
} from '../worker-plane.js';
import { queueRollout, saveRollout, verifyRollout } from '../worker-rollout.mjs';
import { waitForLease } from './lease.mjs';
import {
  counters, observeCreates, replicaIds, requireIsolatedServer, verifyCounters,
} from './native-audit.mjs';

function route(containerId) {
  return parseWorkerHandle(sql(`SELECT container_id FROM "Containers" WHERE id='${containerId}'`));
}

function observation(expected) {
  const row = JSON.parse(sql(`SELECT json_build_object(
      'matching', w.assignment_id='${expected.assignmentId}' AND w.generation=${expected.generation}
                  AND w.worker_id='${expected.workerId}' AND w.desired_state='Present',
      'epoch', n.session_epoch, 'hash', encode(w.spec_hash_sha256,'hex'),
      'ready', w.observed_state='Ready' AND w.observed_session_epoch=n.session_epoch
         AND n.session_id IS NOT NULL AND n.lease_expires_at>clock_timestamp())
    FROM "WorkerWorkloads" w JOIN "WorkerNodes" n ON n.id=w.worker_id
    WHERE w.id='${expected.workloadId}'`));
  assert.equal(row.matching, true, 'workload assignment, generation or desired state changed');
  return row;
}

function leaseState(job) {
  return JSON.parse(sql(`SELECT json_build_object(
    'remainingMs',extract(epoch FROM (a.deadline-clock_timestamp()))*1000,
    'originalOwner',a.claims=1 AND j.status=1 AND j.lease_token IS NOT NULL,
    'sameDeadline',j.lease_expires_at_utc=a.deadline,
    'sameOperation',j.operation_id='${job.operationId}',
    'prematureReceipt',coalesce(j.finished_at_utc<a.deadline,false))
    FROM "ControlPlaneJobs" j CROSS JOIN rollout_audit a WHERE j.id='${job.id}'`));
}

async function health(expected) {
  try {
    const result = await fetch(TARGET + '/healthz', { redirect: 'error', signal: AbortSignal.timeout(1500) });
    return result.status === expected && (expected !== 200 || await result.text() === 'ok');
  } catch {
    return false;
  }
}

export async function runNativeRestart({
  project, docker, agent, interrupted, worker, server, serverImage, gameId, challengeId,
  baseWorkloadSpec, scaledWorkloadSpec, admin, player,
}) {
  const format = '{{.Id}}\t{{index .Config.Labels "com.docker.compose.project"}}\t' +
    '{{index .Config.Labels "com.docker.compose.service"}}\t{{.Image}}\t{{.State.Running}}';
  const serverId = requireIsolatedServer(project, serverImage, docker(['inspect', '--format', format, server]));
  assert.match(worker.id, /^[a-f0-9-]{36}$/);
  assert.equal(new URL(TARGET).hostname, '127.0.0.1');
  const checkAgent = () => {
    assert.ok(!interrupted() && agent.exitCode === null && agent.signalCode === null, 'native agent interrupted');
  };
  async function until(check, label, limit = 30_000) {
    const end = performance.now() + limit;
    do {
      checkAgent();
      if (await check()) return;
      await pause(300);
    } while (performance.now() < end);
    throw new Error(`timed out waiting for ${label}`);
  }
  const base = workloadShape(baseWorkloadSpec);
  const target = workloadShape(scaledWorkloadSpec);
  const lifecycle = `/api/game/${gameId}/container/${challengeId}`;
  const mutation = () => ({ ...player, timeoutMs: 120_000, headers: { 'x-rsctf-operation-id': randomUUID() } });
  const observe = observeCreates(docker, worker.id, base.replicaCount + target.replicaCount);
  const launch = await api('POST', lifecycle, mutation());
  assert.equal(launch.status, 200);
  const container = parseContainerInfo(launch.json);
  assert.ok(container.expectStopAt > Date.now() + 20 * 60_000, 'instance must outlive the lease');
  const first = { ...route(container.id), workerId: worker.id };
  const ready = observation(first);
  assert.ok(ready.ready && ready.epoch === worker.sessionEpoch);
  const initial = replicaIds(docker, { ...first, specHash: ready.hash }, base);
  observe(initial);
  const next = { ...first, generation: first.generation + 1 };
  const rollout = await saveRollout(gameId, challengeId, scaledWorkloadSpec, admin);
  sql(counters);
  docker(['update', '--restart=no', serverId]);

  let job, death;
  // Freeze only the child launched by this runner. The executor can commit
  // desired state, but no new-generation acknowledgement can arrive yet.
  checkAgent();
  assert.equal(agent.kill('SIGSTOP'), true);
  try {
    job = await queueRollout(rollout, admin);
    await until(() => route(container.id).generation === next.generation, 'rollout publication', 15_000);
    assert.ok(!observation(next).ready);
    const active = leaseState(job);
    assert.ok(active.originalOwner && active.sameDeadline && active.remainingMs > 870_000);
    docker(['kill', '--signal=TERM', serverId]);
    await until(() => health(503), 'readiness withdrawal during drain', 5000);
    assert.ok(leaseState(job).originalOwner, 'executor left the running state before interruption');
    docker(['kill', '--signal=KILL', serverId]);
    await until(() => docker(['inspect', '--format', '{{.State.Running}}', serverId]) === 'false',
      'executor exit', 5000);
    death = performance.now();
    assert.ok(leaseState(job).originalOwner, 'interrupted job must retain its lease');
  } finally {
    agent.kill('SIGCONT');
  }
  docker(['start', serverId]);
  await until(() => health(200), 'server restart', 60_000);
  const readyAfterMs = performance.now() - death;
  assert.equal(requireIsolatedServer(project, serverImage, docker(['inspect', '--format', format, serverId])), serverId);
  await until(() => observation(next).epoch > worker.sessionEpoch, 'a new mTLS worker session', 60_000);
  const newEpoch = observation(next).epoch;
  const reconnectedAfterMs = performance.now() - death;
  await until(() => observation(next).ready, 'worker reconciliation', 90_000);
  const convergedAfterMs = performance.now() - death;
  const inventory = async () => {
    const response = await api('GET', '/api/admin/workers', admin);
    assert.equal(response.status, 200);
    assert.ok(auditWorkerContinuity([worker], response.json, [worker.id],
      { expectedReconnectIds: [worker.id] }).valid, 'worker did not reconnect on a newer live session');
    const current = response.json.find(row => row.id === worker.id);
    assert.ok(current.sessionEpoch === newEpoch && current.certificateSerial === worker.certificateSerial);
  };
  await inventory();
  const specHash = observation(next).hash;
  const current = { ...next, specHash };
  const replacements = replicaIds(docker, current, target);
  const all = [...initial, ...replacements];
  assert.equal(new Set(all).size, all.length, 'retired replica was reused');
  const exactTopology = () => {
    checkAgent();
    const row = observation(next);
    assert.ok(row.ready && row.hash === specHash && row.epoch === newEpoch, 'lost current ready observation');
    assert.deepEqual({ ...route(container.id), workerId: worker.id }, next);
    assert.deepEqual(replicaIds(docker, current, target), replacements, 'replica identity changed');
    observe(all);
  };
  const lease = await waitForLease(() => {
    exactTopology();
    return leaseState(job);
  });
  const completed = await waitForControlJob(job, 'native rollout recovery', 30_000, admin);
  const deathToObservedCompletionMs = performance.now() - death;
  verifyRollout(completed, job, 1, true);
  const replay = await queueRollout(rollout, admin);
  verifyRollout(replay, job, 1, true);
  assert.equal(replay.finishedAtUtc, completed.finishedAtUtc, 'terminal receipt changed on replay');
  await inventory();
  exactTopology();
  const audit = JSON.parse(sql(`SELECT json_build_object(
      'claims',claims,'receipts',receipts,'generations',generations,'stale_writes',stale_writes,
      'early_claims',early_claims,'gap',extract(epoch FROM (j.finished_at_utc-a.deadline))*1000)
    FROM rollout_audit a CROSS JOIN "ControlPlaneJobs" j WHERE j.id='${job.id}'`));
  verifyCounters(audit);
  const removed = await api('DELETE', lifecycle, mutation());
  assert.equal(removed.status, 200);
  await until(() => sql(`SELECT count(*) FROM "WorkerWorkloads" WHERE id='${next.workloadId}'
      AND assignment_id='${next.assignmentId}' AND generation=${next.generation + 1}
      AND desired_state='Absent' AND observed_state='Absent'`) === '1' &&
      !docker(['ps', '--all', '--quiet', '--filter', `label=io.rsctf.worker.id=${worker.id}`]),
    'exact teardown on the reconnected worker', 60_000);
  observe(all);
  return {
    scenario: 'native-worker-sigterm-crash', role: 'all', productionLeaseSeconds: 900,
    readyAfterMs, reconnectedAfterMs, convergedAfterMs, deathToObservedCompletionMs,
    ...lease, receiptAfterExpiryMs: audit.gap, committedReceipts: audit.receipts,
    claims: audit.claims, earlyClaims: audit.early_claims, staleWrites: audit.stale_writes,
    initialReplicas: initial.length, replacementReplicas: replacements.length, observedCreates: all.length,
    workerSessionAdvanced: true, generationAdvances: audit.generations, replayPreserved: true, absent: true,
  };
}
