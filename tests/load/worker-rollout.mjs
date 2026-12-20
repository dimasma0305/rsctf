import { randomUUID } from 'node:crypto';
import { api, setChallenge } from './applib.mjs';
import { unwrapResponse } from './worker-plane.js';

export async function saveRollout(gameId, challengeId, workloadSpec, auth) {
  const saved = await setChallenge(gameId, challengeId, { workloadSpec }, auth);
  const identity = unwrapResponse(saved.json)?.workloadIdentity;
  if (!/^workload:sha256:[0-9a-f]{64}$/.test(identity || '')) {
    throw new Error('expected an immutable workload identity from the saved challenge');
  }
  return { gameId, challengeId, identity, operationId: randomUUID() };
}

export async function queueRollout({ gameId, challengeId, identity, operationId }, auth) {
  const response = await api('POST', `/api/edit/games/${gameId}/challenges/${challengeId}/workload/rollout`, {
    ...auth,
    headers: { 'idempotency-key': operationId, 'x-rsctf-expected-workload': identity },
  });
  const job = unwrapResponse(response.json);
  if (response.status !== 202 || job?.kind !== 'WorkloadRollout' || job.operationId !== operationId ||
      job.gameId !== gameId || job.challengeId !== challengeId ||
      !/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(job.id || '')) {
    throw new Error(`rollout did not acknowledge the requested operation (HTTP ${response.status})`);
  }
  return job;
}

export function verifyRollout(completed, queued, count, recovered) {
  const result = completed?.result;
  if (completed?.status !== 'Succeeded' || completed.id !== queued.id ||
      completed.operationId !== queued.operationId || completed.kind !== 'WorkloadRollout' ||
      completed.gameId !== queued.gameId || completed.challengeId !== queued.challengeId ||
      result?.matched !== count || result.updated !== (recovered ? 0 : count) ||
      result.alreadyCurrent !== (recovered ? count : 0) ||
      ['failed', 'stale', 'incompatible', 'insufficientCapacity'].some(field => result[field] !== 0)) {
    throw new Error('worker rollout receipt did not match the requested operation and workload counts');
  }
}
