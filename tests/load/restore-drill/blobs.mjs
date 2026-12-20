import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import { mkdir, readFile, writeFile, rm } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { validateVersions } from './history.mjs'

const execute = promisify(execFile)
export async function blobFixture(directory, id, roots, backend, settings = process.env) {
  assert.ok(['local', 's3'].includes(backend))
  assert.match(id, /^[a-f0-9]{16}$/)
  const prefix = root => {
    const index = roots.indexOf(root)
    assert.ok(index >= 0, 'only owned storage roots are allowed')
    return `restore-drill-${id}-${index}`
  }
  const key = hash => {
    assert.match(hash, /^[a-f0-9]{64}$/)
    return `${hash.slice(0, 2)}/${hash.slice(2, 4)}/${hash}`
  }
  const localPath = (root, hash) => { prefix(root); return path.join(root, key(hash)) }
  const config = {}
  const versioned = settings.RESTORE_S3_VERSIONED === '1'
  assert.ok(!versioned || backend === 's3', 'version history requires the S3 fixture')
  let credentialFile
  if (backend === 's3') {
    const endpoint = new URL(settings.RSCTF_S3_ENDPOINT)
    assert.equal(endpoint.hostname, '127.0.0.1', 'restore S3 fixture must use loopback')
    assert.equal(endpoint.protocol, 'http:')
    assert.equal(endpoint.pathname, '/')
    assert.ok(!endpoint.username && !endpoint.password && !endpoint.search && !endpoint.hash)
    for (const name of ['RSCTF_S3_BUCKET', 'RSCTF_S3_ACCESS_KEY', 'RSCTF_S3_SECRET_KEY']) {
      const value = settings[name]
      assert.ok(value && !/[\r\n]/.test(value), `${name} is required`)
      config[name] = value
    }
    assert.match(config.RSCTF_S3_BUCKET, /^[a-z0-9][a-z0-9.-]+$/)
    config.RSCTF_S3_ENDPOINT = endpoint.origin
    config.RSCTF_S3_REGION = 'us-east-1'
    credentialFile = path.join(directory, 'curl-credentials')
    await writeFile(credentialFile,
      'user = ' + JSON.stringify(config.RSCTF_S3_ACCESS_KEY + ':' + config.RSCTF_S3_SECRET_KEY) + '\n',
      { mode: 0o600 })
  }
  async function signedRequest(target, method, bytes) {
    const input = path.join(directory, 'object-input')
    if (bytes) await writeFile(input, bytes, { mode: 0o600 })
    let output
    try {
      output = (await execute('curl', [
        '--disable', '--noproxy', '*', '--silent', '--show-error', '--max-time', '10', '--config', credentialFile,
        '--aws-sigv4', 'aws:amz:us-east-1:s3', '--request', method,
        '--write-out', '%{http_code}', ...(bytes ? ['--data-binary', '@' + input] : []),
        `${config.RSCTF_S3_ENDPOINT}/${config.RSCTF_S3_BUCKET}${target}`,
      ], { encoding: 'buffer', timeout: 15_000, maxBuffer: 2 * 1024 * 1024 })).stdout
    } catch { throw new Error('disposable S3 fixture request failed') }
    const status = Number(output.subarray(-3).toString())
    if (status === 404) throw Object.assign(new Error('restored object is missing'), { code: 'ENOENT' })
    assert.ok(status >= 200 && status < 300, `S3 fixture HTTP ${status}`)
    return output.subarray(0, -3)
  }
  const request = (root, object, method, bytes) => signedRequest('/' + prefix(root) + '/' + object, method, bytes)
  async function metadata(query) {
    const file = path.join(directory, 'metadata.xml')
    await writeFile(file, await signedRequest(query, 'GET'), { mode: 0o600 })
    const parser = fileURLToPath(new URL('./list-versions.py', import.meta.url))
    const { stdout } = await execute('python3', ['-I', parser, file], { timeout: 5000 })
    return JSON.parse(stdout)
  }
  const seen = new Set()
  async function versions(root) {
    assert.ok(versioned)
    const rows = await metadata('?max-keys=65&prefix=' + prefix(root) + '&versions=')
    const allowed = new Map([...seen].map(hash => [key(hash), hash]))
    allowed.set('.rsctf-health', null)
    return validateVersions(rows, prefix(root), allowed)
  }
  async function purge(root) {
    for (const { name, version } of await versions(root)) {
      await request(root, name + '?versionId=' + encodeURIComponent(version), 'DELETE')
    }
    assert.equal((await versions(root)).length, 0, 'version cleanup incomplete')
  }
  if (backend === 's3') {
    const status = await metadata('?versioning=')
    assert.equal(status, versioned ? 'Enabled' : 'Disabled', 'unexpected disposable bucket versioning state')
    if (versioned) {
      for (const root of roots) {
        assert.equal((await versions(root)).length, 0, 'disposable prefix is already in use')
      }
    }
  }
  function exact(root, hash, version, method) {
    assert.ok(versioned && seen.has(hash))
    assert.ok(version && version !== 'null' && /^[a-zA-Z0-9+/=_.~-]{1,1024}$/.test(version))
    return request(root, key(hash) + '?versionId=' + encodeURIComponent(version), method)
  }
  return {
    versioned, versions, purge,
    readVersion: (root, hash, version) => exact(root, hash, version, 'GET'),
    removeVersion: (root, hash, version) => exact(root, hash, version, 'DELETE'),
    config(root) { return { ...config, RSCTF_STORAGE_BACKEND: backend,
      ...(backend === 's3' ? { RSCTF_S3_PREFIX: prefix(root) } : {}) } },
    async read(root, hash) {
      return backend === 's3' ? request(root, key(hash), 'GET') : readFile(localPath(root, hash))
    },
    async write(root, hash, bytes) {
      seen.add(hash)
      if (backend === 's3') return request(root, key(hash), 'PUT', bytes)
      const target = localPath(root, hash)
      await mkdir(path.dirname(target), { recursive: true })
      await writeFile(target, bytes)
    },
    async remove(root, hash) {
      if (backend === 's3') return request(root, key(hash), 'DELETE')
      await rm(localPath(root, hash))
    },
    async cleanup() {
      if (backend !== 's3') return
      for (const root of roots) {
        if (versioned) {
          await purge(root)
          continue
        }
        for (const hash of seen) await request(root, key(hash), 'DELETE')
        await request(root, '.rsctf-health', 'DELETE')
      }
    },
  }
}
