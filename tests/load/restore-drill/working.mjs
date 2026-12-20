import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { lstat, mkdir, readFile, realpath, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

const execute = promisify(execFile)
const probe = fileURLToPath(new URL('./working.py', import.meta.url))

async function privateDirectory(dir) {
  assert.ok(path.isAbsolute(dir) && await realpath(dir) === dir, 'canonical absolute storage directory required')
  const info = await lstat(dir)
  assert.ok(info.isDirectory() && info.uid === process.getuid() && !(info.mode & 0o077),
    'working storage must be a private directory owned by the current user')
  return info
}

export async function workingFixture(local, env = process.env) {
  assert.equal(env.RSCTF_RESTORE_DISPOSABLE, '1', 'explicit disposable fixture acknowledgement required')
  const multiHost = env.RESTORE_SHARED_PARENT !== undefined || env.RESTORE_SHARED_ID !== undefined
  const parent = multiHost ? env.RESTORE_SHARED_PARENT : local
  const run = multiHost ? env.RESTORE_SHARED_ID : randomBytes(16).toString('hex')
  assert.ok(typeof run === 'string' && /^[0-9a-f]{32}$/.test(run), '32 hexadecimal digits required for shared run')
  assert.ok(typeof parent === 'string' && parent !== '/', 'private shared parent required')
  await privateDirectory(parent)
  const root = path.join(parent, 'rsctf-restore-' + run)
  await mkdir(root, { mode: 0o700 })
  const original = await privateDirectory(root)
  const marker = path.join(root, 'owner')
  await writeFile(marker, run, { flag: 'wx', mode: 0o600 })
  async function owned() {
    const current = await privateDirectory(root)
    assert.ok(current.dev === original.dev && current.ino === original.ino &&
      (await lstat(marker)).isFile() && await readFile(marker, 'utf8') === run, 'working directory ownership changed')
  }
  const files = path.join(root, 'files')
  const recovered = path.join(root, 'recovered')
  return {
    files, recovered, multiHost,
    async verify(phase) {
      assert.ok(['files', 'recovered'].includes(phase))
      await owned()
      const start = performance.now()
      await execute('python3', ['-I', probe, multiHost ? 'owner' : 'local-owner', root, phase, run], {
        env: { PATH: process.env.PATH, RSCTF_RESTORE_DISPOSABLE: '1' }, timeout: 110_000,
      })
      return { event: 'working-storage-' + phase, multiHost,
        lockConflict: true, lockRecovery: true, peerPublication: true,
        milliseconds: performance.now() - start }
    },
    async removeSource() {
      await owned()
      assert.ok((await lstat(files)).isDirectory(), 'unexpected working source')
      await rm(files, { recursive: true })
    },
    async cleanup() {
      await owned()
      await rm(root, { recursive: true })
    },
  }
}
