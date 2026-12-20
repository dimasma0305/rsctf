import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { blobFixture } from '../restore-drill/blobs.mjs'
import { replayHistory, validateVersions } from '../restore-drill/history.mjs'
import { workingFixture } from '../restore-drill/working.mjs'
import { restoreSeed } from '../restore-drill/seed.mjs'

test('restore and shutdown seed all object references including the closed capture', async () => {
  const { statement, user, hashes, payloads } = await restoreSeed()
  assert.doesNotMatch(statement, /:[A-Z][A-Z_0-9]*:/)
  assert.ok(statement.includes(user))
  assert.equal(payloads.length, 3)
  assert.equal(new Set(hashes).size, 3)
  for (const [i, bytes] of payloads.entries()) {
    assert.ok(statement.includes(`(${i + 1},'${hashes[i]}',now(),${bytes.length},`))
  }
  assert.match(statement, /'fixture\.pcap',24,now\(\),'[a-f0-9-]{36}',3\)/)
  assert.notEqual((await restoreSeed()).user, user)
})

const script = fileURLToPath(new URL('../restore-drill.mjs', import.meta.url))
const parser = fileURLToPath(new URL('../restore-drill/list-versions.py', import.meta.url))
const env = {
  PATH: process.env.PATH,
  ARCHITECTURE_RUNTIME_BINARY: '/nonexistent/rsctf-restore-fixture',
  RESTORE_PG_CONTAINER: 'disposable-fixture',
  RSCTF_TEST_DATABASE_URL: 'postgres://fixture:fixture@127.0.0.1:5432/postgres',
  RSCTF_RESTORE_DISPOSABLE: '1',
}
test('restore object operations cannot address foreign roots, traversal hashes or remote S3', async () => {
  const store = await blobFixture('/unused', '1234567890abcdef', ['/owned'], 'local')
  await assert.rejects(store.remove('/foreign', 'a'.repeat(64)), /only owned storage roots/)
  await assert.rejects(store.read('/owned', '../outside'), /match/)
  await assert.rejects(blobFixture('/unused', '1234567890abcdef', ['/owned'], 's3',
    { RSCTF_S3_ENDPOINT: 'http://production.invalid' }), /must use loopback/)
})

async function privateTemp(t) {
  const dir = await mkdtemp(path.join(tmpdir(), 'rsctf-restore-contract-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  return dir
}

test('S3 listing preserves delete-marker order and rejects truncated, ambiguous or foreign history', async t => {
  const file = path.join(await privateTemp(t), 'listing.xml')
  const allowed = new Map([['poster', 'hash']])
  const xml = `<ListVersionsResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
    <IsTruncated>false</IsTruncated>
    <Version><Key>owned/poster</Key><VersionId>a</VersionId><IsLatest>true</IsLatest><LastModified>2026-12-01T00:00:00.003Z</LastModified></Version>
    <DeleteMarker><Key>owned/poster</Key><VersionId>b</VersionId><IsLatest>false</IsLatest><LastModified>2026-12-01T00:00:00.002Z</LastModified></DeleteMarker>
    <Version><Key>owned/poster</Key><VersionId>c</VersionId><IsLatest>false</IsLatest><LastModified>2026-12-01T00:00:00.001Z</LastModified></Version>
  </ListVersionsResult>`
  const parse = async input => {
    await writeFile(file, input)
    return spawnSync('python3', ['-I', parser, file], { encoding: 'utf8', timeout: 5000 })
  }
  const result = await parse(xml)
  assert.equal(result.status, 0)
  const rows = JSON.parse(result.stdout)
  const versions = validateVersions(rows, 'owned', allowed)
  assert.deepEqual(versions.map(v => [v.version, v.deleted]), [['a', false], ['b', true], ['c', false]])
  assert.deepEqual(validateVersions([rows[1], rows[0], rows[2]], 'owned', allowed), versions)
  assert.throws(() => validateVersions(rows.slice(1), 'owned', allowed), /ambiguous/)
  for (const replacement of [
    { modified: null }, { modified: 'invalid' }, { modified: rows[0].modified },
    { modified: '2026-12-01T00:00:00.004Z' },
    { key: 'owned-other/poster' }, { key: 'owned/unseen' }, { version: 'null' },
    { version: 'c' }, { latest: 'true' }, { version: 'a&versionId=b' },
  ]) {
    assert.throws(() => validateVersions([rows[0], { ...rows[1], ...replacement }, rows[2]], 'owned', allowed))
  }
  assert.throws(() => validateVersions(Array(65).fill(rows[0]), 'owned', allowed), /bound/)
  assert.notEqual((await parse(xml.replace('false', 'true'))).status, 0)
  assert.notEqual((await parse('<!DOCTYPE x>' + xml)).status, 0)
})

test('an incomplete version inventory fails before any destination request', async t => {
  const dir = await privateTemp(t)
  await writeFile(path.join(dir, 'history.json'), '[]')
  await assert.rejects(replayHistory({}, 'dest', ['a', 'b'], dir), /unexpected archive inventory/)
})

test('shared fixture refuses an existing run or a changed cleanup marker', async t => {
  const parent = await privateTemp(t)
  const config = { ...env, RESTORE_SHARED_PARENT: parent, RESTORE_SHARED_ID: '1'.repeat(32) }
  await assert.rejects(workingFixture(parent, { ...config, RESTORE_SHARED_ID: '../bad' }), /32 hexadecimal/)
  const fixture = await workingFixture(parent, config)
  await assert.rejects(workingFixture(parent, config), { code: 'EEXIST' })
  const marker = path.join(path.dirname(fixture.files), 'owner')
  await writeFile(marker, 'reassigned')
  await assert.rejects(fixture.cleanup(), /ownership changed/)
  assert.equal(await readFile(marker, 'utf8'), 'reassigned')
})

test('two local clients check lock exclusion and refuse a restore missing peer data', async t => {
  const dir = await privateTemp(t)
  const fixture = await workingFixture(dir, env)
  for (const root of [fixture.files, fixture.recovered]) {
    await mkdir(path.join(root, 'repositories'), { recursive: true })
    await writeFile(path.join(root, 'repositories', 'restore-marker'), 'mutable working state\n')
  }
  const observation = await fixture.verify('files')
  assert.equal(observation.multiHost, false)
  assert.equal(observation.lockConflict && observation.lockRecovery && observation.peerPublication, true)
  await writeFile(path.join(fixture.recovered, 'repositories', 'peer-state'), 'wrong')
  await assert.rejects(fixture.verify('recovered'), /Missing peer state/)
  await fixture.cleanup()
})
for (const [name, overrides, expected] of [
  ['explicit disposable acknowledgement', { RSCTF_RESTORE_DISPOSABLE: '' }, /explicit disposable fixture acknowledgement/],
  ['loopback database', { RSCTF_TEST_DATABASE_URL: 'postgres://fixture:fixture@production.invalid/db' }, /only loopback disposable PostgreSQL/],
  ['container argument validation', { RESTORE_PG_CONTAINER: '--privileged' }, /disposable PostgreSQL container/],
  ['absolute binary', { ARCHITECTURE_RUNTIME_BINARY: 'rsctf' }, /absolute tested server binary/],
]) {
  test(`restore drill refuses unsafe setup: ${name}`, () => {
    const result = spawnSync(process.execPath, [script], { env: { ...env, ...overrides }, encoding: 'utf8', timeout: 5000 })
    assert.equal(result.status, 1)
    assert.match(result.stderr, expected)
  })
}
