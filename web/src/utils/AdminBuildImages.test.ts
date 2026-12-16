import assert from 'node:assert/strict'
import test from 'node:test'
import {
  ADMIN_BUILD_IMAGES_CACHE_KEY,
  ADMIN_BUILD_STORAGE_CACHE_KEY,
  describeBuildImage,
  refreshAdminBuildImageViews,
} from './AdminBuildImages'

const name = 'ghcr.io/tcp1p/tryhard-relay-vault-v3'
const digest = 'sha256:' + 'abcdef01'.repeat(8)
const pinned = `${name}@${digest}`

test('build image imports show the repository once and shorten only the hash', () => {
  const expected = { name, digest, shortDigest: 'sha256:abcdef01abcd…', reference: pinned }
  assert.deepEqual(describeBuildImage(pinned, pinned), expected)
  assert.deepEqual(describeBuildImage(pinned, null), expected)
  assert.deepEqual(describeBuildImage(null, pinned), expected)
  assert.deepEqual(describeBuildImage(pinned, digest), expected)
})

test('build image tags, local images and digest-only results keep the original copy value', () => {
  const tag = 'localhost:5000/project/service:v3'
  assert.deepEqual(describeBuildImage(tag, digest), {
    name: tag,
    reference: tag,
    digest,
    shortDigest: 'sha256:abcdef01abcd…',
  })
  assert.equal(describeBuildImage(tag, tag)?.shortDigest, undefined)
  assert.equal(describeBuildImage(null, digest)?.name, '')
  assert.equal(describeBuildImage(null, digest)?.reference, digest)
  assert.equal(describeBuildImage(null, null), null)
})

test('build image mutations refresh inventory and storage views', async () => {
  const refreshed: string[] = []
  await refreshAdminBuildImageViews(async (key) => {
    refreshed.push(key)
  })

  assert.deepEqual(refreshed.sort(), [ADMIN_BUILD_IMAGES_CACHE_KEY, ADMIN_BUILD_STORAGE_CACHE_KEY].sort())
})
