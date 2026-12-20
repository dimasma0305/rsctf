import assert from 'node:assert/strict'
import { createHash, randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'

// Both drills seed the same relational graph. Only restore writes the backing blobs.
export async function restoreSeed() {
  const template = await readFile(new URL('./seed.sql', import.meta.url), 'utf8')
  const user = randomUUID()
  const values = { USER: user, CLOSED: randomUUID() }
  const blobs = {
    POSTER: Buffer.from('restore drill poster\n'),
    WRITEUP: Buffer.from('%PDF-1.4\nrestore drill writeup\n'),
    // Synthetic empty file header, with no packet bodies or live event data.
    CAPTURE: Buffer.from('d4c3b2a1020004000000000000000000ffff000001000000', 'hex'),
  }
  for (const [key, bytes] of Object.entries(blobs)) {
    values[key] = createHash('sha256').update(bytes).digest('hex')
    values[key + '_SIZE'] = bytes.length
  }
  const statement = template.replace(/:([A-Z][A-Z_0-9]*):/g, (_, key) => {
    assert.ok(Object.hasOwn(values, key), 'Unbound drill seed field ' + key)
    return String(values[key])
  })
  return { user, statement, payloads: Object.values(blobs), hashes: Object.keys(blobs).map(key => values[key]) }
}
