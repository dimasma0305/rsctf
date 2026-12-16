import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import test from 'node:test'
import { adminImportRequestSignature, retainAdminImportOperation } from './AdminImportOperations'
import { passwordResetRequestSignature, retainPasswordResetOperation } from './PasswordResetOperations'
import { sha256Digest } from './Sha256'

const jsonDigest = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex')

test('CSV import and password recovery work with only HTTP-safe browser randomness', async (context) => {
  const random = globalThis.crypto.getRandomValues.bind(globalThis.crypto)
  context.mock.getter(globalThis, 'crypto', () => ({ getRandomValues: random }))
  const records = new Map<string, string>()
  const tab = {
    getItem: (key: string) => records.get(key) ?? null,
    setItem: (key: string, value: string) => records.set(key, value),
    removeItem: (key: string) => records.delete(key),
  }
  const request = { users: [{ realName: 'Åsa 🦊', email: 'example@example.test' }], eventAssignments: [{ gameId: 4 }] }
  const signature = await adminImportRequestSignature(request)
  assert.equal(signature, jsonDigest(request))
  const imported = retainAdminImportOperation(tab, signature, null)
  assert.equal(retainAdminImportOperation(tab, signature, null).operationId, imported.operationId)

  const reset = await passwordResetRequestSignature('fixture-link', 'example@example.test')
  assert.equal(reset, jsonDigest(['fixture-link', 'example@example.test']))
  const recovery = retainPasswordResetOperation(tab, reset, null)
  assert.equal(retainPasswordResetOperation(tab, reset, null).operationId, recovery.operationId)
  assert.notEqual(imported.operationId, recovery.operationId)
  for (const operation of [imported, recovery]) {
    assert.match(operation.operationId, /^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/)
  }
  assert.doesNotMatch([...records.values()].join(''), /fixture-link|example@example.test|Åsa/)
})

test('native and fallback SHA-256 hash the same byte range, including empty inputs', async (context) => {
  const native = globalThis.crypto
  const part = Uint8Array.of(9, 255, 0, 0x80, 5).subarray(1, 4)
  for (const cryptoApi of [native, { subtle: {} }, undefined]) {
    context.mock.getter(globalThis, 'crypto', () => cryptoApi)
    for (const input of [new Uint8Array(), part, part.buffer]) {
      const expected = createHash('sha256').update(new Uint8Array(input)).digest('hex')
      assert.equal(Buffer.from(await sha256Digest(input)).toString('hex'), expected)
    }
  }
})
