// Shared by the runner, k6 and deterministic contract tests.
export const seconds = 30;
export const arrivals = 2;
export const operations = seconds * arrivals;

export function validOpen(body, expected) {
  return body?.id === expected.id && body?.entry === expected.entry && body?.status === 'Running' &&
    Number.isSafeInteger(body.expectStopAt) && body.expectStopAt >= expected.stop;
}

export function checkOpenIntegrity(before, after) {
  if (!before || !after || after.id !== before.id || after.entry !== before.entry ||
      after.backend !== before.backend || after.stop < before.stop)
    throw new Error('Shared publication changed or lease regressed');
  if (before.running !== 0 || after.running !== 0 || after.launches !== before.launches ||
      after.receipts - before.receipts !== operations || after.distinctActors < operations / 2)
    throw new Error('Unexpected launch, owner, or replay receipt count');
  const owners = after.observations - before.observations;
  if (owners < 4 || owners > 7) throw new Error('Runtime verification was starved or repeated too often');
}
