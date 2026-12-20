import assert from 'node:assert/strict'
import { execFile, spawnSync } from 'node:child_process'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'
import { requireStateless } from '../control-job-shutdown/cleanup.mjs'
import { adResetScope, waitForLease } from '../control-job-shutdown/lease.mjs'

const script = fileURLToPath(new URL('../control-job-shutdown.mjs', import.meta.url))

test('reset lease scope follows the service and rejects absent identities', () => {
  assert.equal(adResetScope(17), 'ad-service:17')
  assert.notEqual(adResetScope(17), adResetScope(18))
  for (const invalid of [null, undefined, 0, -1, 1.5, '17']) {
    assert.throws(() => adResetScope(invalid), /positive service ID/)
  }
})

test('natural recovery samples ownership until database expiry with bounded polling', async () => {
  let clock = 0
  const sample = () => ({ remainingMs: 890_000 - clock, originalOwner: true, sameOperation: true,
    sameDeadline: true, prematureReceipt: false })
  const options = { now: () => clock, sleep: async milliseconds => { clock += milliseconds } }
  const evidence = await waitForLease(sample, options)
  assert.equal(evidence.observedLeaseWaitMs, 890_000)
  assert.equal(evidence.leaseChecks, 179)
  for (const fault of [{ originalOwner: false }, { sameOperation: false }, { sameDeadline: false },
    { prematureReceipt: true }, { remainingMs: 910_000 }, { remainingMs: 0 }]) {
    clock = 0
    await assert.rejects(waitForLease(() => ({ ...sample(), ...fault }), options))
  }
  clock = 0
  await assert.rejects(waitForLease(() => ({ ...sample(), remainingMs: 900_000 }), options), /did not expire/)
})

test('shutdown cleanup requires explicit proof of an empty mount list', async () => {
  const inspect = Mounts => async args => {
    assert.deepEqual(args, ['inspect', 'fixture'])
    return { stdout: JSON.stringify([{ Mounts }]) }
  }
  await requireStateless(inspect([]), 'fixture')
  for (const mounts of [undefined, null, [{}], [{ Type: 'bind' }], [{ Type: 'volume' }]]) {
    await assert.rejects(requireStateless(inspect(mounts), 'fixture'), /stateless/)
  }
})

test('real Docker cleanup leaves an unexpected mount attached', {
  skip: !process.env.RSCTF_REAL_DOCKER_RETRY_IMAGE,
}, async () => {
  const execute = promisify(execFile)
  const docker = args => execute('docker', ['--host=unix:///var/run/docker.sock', ...args], { timeout: 10000 })
  const { stdout } = await docker(['create', '--volume', '/audit-cleanup', '--entrypoint', '/bin/true', process.env.RSCTF_REAL_DOCKER_RETRY_IMAGE])
  const id = stdout.trim()
  try {
    const inspect = JSON.parse((await docker(['inspect', id])).stdout)[0]
    const volume = inspect.Mounts.find(mount => mount.Destination === '/audit-cleanup').Name
    await assert.rejects(requireStateless(docker, id), /stateless/)
    const after = JSON.parse((await docker(['inspect', id])).stdout)[0]
    assert.equal(after.Mounts.find(mount => mount.Destination === '/audit-cleanup').Name, volume)
  } finally {
    await docker(['rm', '--force', '--volumes', id]).catch(() => {})
  }
})
const env = {
  PATH: process.env.PATH,
  ARCHITECTURE_RUNTIME_BINARY: '/nonexistent/shutdown-fixture',
  SHUTDOWN_PG_CONTAINER: 'disposable-fixture',
  RSCTF_TEST_DATABASE_URL: 'postgres://fixture:fixture@127.0.0.1:5432/postgres',
  RSCTF_SHUTDOWN_DISPOSABLE: '1',
}
for (const [name, overrides, expected] of [
  ['acknowledgement', { RSCTF_SHUTDOWN_DISPOSABLE: '' }, /explicit disposable acknowledgement/],
  ['remote database', { RSCTF_TEST_DATABASE_URL: 'postgres://fixture@production.invalid/db' }, /only loopback PostgreSQL/],
  ['container option injection', { SHUTDOWN_PG_CONTAINER: '--privileged' }, /disposable PostgreSQL container/],
  ['relative binary', { ARCHITECTURE_RUNTIME_BINARY: 'rsctf' }, /absolute tested server binary/],
  ['invalid lease mode', { SHUTDOWN_LEASE_MODE: 'accelerated' }, /invalid lease mode/],
  ['development lease measurement', { SHUTDOWN_LEASE_MODE: 'natural', SHUTDOWN_ROLE: 'development',
    SHUTDOWN_SCENARIO: 'rollout' }, /natural expiry requires the production control role/],
  ['CI development fallback', { CI: 'true', SHUTDOWN_ROLE: 'development', SHUTDOWN_SCENARIO: 'rollout' }, /CI requires production confinement/],
]) {
  test(`shutdown harness refuses unsafe setup: ${name}`, () => {
    const result = spawnSync(process.execPath, [script], { env: { ...env, ...overrides }, encoding: 'utf8', timeout: 5000 })
    assert.equal(result.status, 1)
    assert.match(result.stderr, expected)
  })
}
