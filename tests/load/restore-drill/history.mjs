// The disposable fixture has a small known key set. Refuse truncated lists,
// ambiguous heads, null versions and foreign keys before replay or cleanup.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'

const digest = bytes => createHash('sha256').update(bytes).digest('hex')
const previous = Buffer.from('superseded restore fixture\n')
const retired = Buffer.from('retired restore fixture\n')
const retiredHash = digest(retired)

export function validateVersions(rows, prefix, allowed) {
  assert.ok(Array.isArray(rows) && rows.length <= 64, 'version inventory exceeds fixture bound')
  // RustFS lists delete markers separately from ordinary versions. Reconstruct
  // each key's timeline from the server timestamps before checking IsLatest.
  const ordered = rows.map(row => {
    assert.match(row.modified, /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,3})?Z$/, 'invalid version timestamp')
    const time = Date.parse(row.modified)
    assert.ok(Number.isFinite(time), 'invalid version timestamp')
    return { ...row, time }
  }).sort((a, b) => b.time - a.time)
  const previousTime = new Map()
  const seen = new Set()
  return ordered.map(({ key, version, deleted, latest, time }) => {
    assert.ok(typeof key === 'string' && key.startsWith(prefix + '/'), 'foreign version prefix')
    const name = key.slice(prefix.length + 1)
    assert.ok(allowed.has(name), 'unknown version key')
    assert.ok(typeof version === 'string' && version !== 'null' &&
      /^[a-zA-Z0-9+/=_.~-]{1,1024}$/.test(version), 'invalid object version')
    assert.equal(typeof deleted, 'boolean')
    assert.notEqual(time, previousTime.get(name), 'ambiguous object version timestamps')
    assert.equal(latest, previousTime.has(name) ? 'false' : 'true', 'ambiguous object version order')
    previousTime.set(name, time)
    const identity = name + ':' + version
    assert.ok(!seen.has(identity), 'duplicate object version')
    seen.add(identity)
    return { name, hash: allowed.get(name), version, deleted }
  })
}

export async function seedHistory(store, root, poster) {
  await store.write(root, poster, previous)
  await store.remove(root, poster)
  await store.write(root, retiredHash, retired)
  await store.remove(root, retiredHash)
}

function expectedHistory([poster, ...immutable]) {
  return [
    [poster, [digest(previous), null, poster]],
    ...immutable.map(hash => [hash, [hash]]),
    [retiredHash, [retiredHash, null]],
  ]
}

// S3 assigns new version IDs and timestamps at replay. Compare the ordered
// content fingerprints and delete markers per key instead of those IDs.
async function inventory(store, root, hashes, output) {
  const versions = await store.versions(root)
  const entries = []
  for (const [hash, expected] of expectedHistory(hashes)) {
    const rows = versions.filter(v => v.hash === hash).reverse()
    assert.equal(rows.length, expected.length, 'incomplete object history')
    for (const [index, row] of rows.entries()) {
      const bytes = row.deleted ? null : await store.readVersion(root, hash, row.version)
      const fingerprint = bytes === null ? null : digest(bytes)
      assert.equal(fingerprint, expected[index], 'version content or marker mismatch')
      if (output && bytes !== null) {
        await writeFile(path.join(output, 'version-' + entries.length), bytes, { mode: 0o600, flag: 'wx' })
      }
      entries.push({ hash, fingerprint })
    }
    if (expected.at(-1) === null) {
      await assert.rejects(store.read(root, hash), { code: 'ENOENT' })
    }
  }
  return entries
}

export async function archiveHistory(store, root, hashes, output) {
  const entries = await inventory(store, root, hashes, output)
  await writeFile(path.join(output, 'history.json'), JSON.stringify(entries), { mode: 0o600, flag: 'wx' })
  return { versions: entries.filter(e => e.fingerprint !== null).length,
    deleteMarkers: entries.filter(e => e.fingerprint === null).length }
}

export async function replayHistory(store, root, hashes, input) {
  const saved = JSON.parse(await readFile(path.join(input, 'history.json'), 'utf8'))
  const expected = expectedHistory(hashes).flatMap(([hash, values]) =>
    values.map(fingerprint => ({ hash, fingerprint })))
  assert.deepEqual(saved, expected, 'unexpected archive inventory')
  // Validate all payloads before publishing anything.
  const payloads = []
  for (const [index, entry] of saved.entries()) {
    if (entry.fingerprint === null) {
      payloads.push(null)
    } else {
      const bytes = await readFile(path.join(input, 'version-' + index))
      assert.equal(digest(bytes), entry.fingerprint, 'historical payload hash mismatch')
      payloads.push(bytes)
    }
  }
  assert.equal((await store.versions(root)).length, 0, 'restore prefix must be empty')
  for (const [index, { hash }] of saved.entries()) {
    if (payloads[index] === null) await store.remove(root, hash)
    else await store.write(root, hash, payloads[index])
  }
  assert.deepEqual(await inventory(store, root, hashes), saved)
}

export async function rejectHistoryLoss(store, root, hashes) {
  const [poster] = hashes
  const versions = (await store.versions(root)).filter(v => v.hash === poster)
  assert.equal(versions.length, 3)
  await store.removeVersion(root, poster, versions[2].version)
  assert.equal(digest(await store.read(root, poster)), poster, 'current poster must remain intact')
  await assert.rejects(inventory(store, root, hashes), /incomplete object history/)
}
