import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { pathToFileURL } from 'node:url'
import { baitProxy, devHoneypots, readBaits } from '../../web/plugins/vite-honeypots.mjs'

test('dev proxy covers the complete Rust inventory and only exact registered aliases', () => {
  const source = readFileSync(new URL('../../src/controllers/honeypot.rs', import.meta.url), 'utf8')
  const paths = readBaits(source)
  const [[expression, rule]] = Object.entries(baitProxy(paths, 'http://localhost'))
  const matches = new RegExp(expression)
  for (const path of paths) {
    const alias = '/api' + path
    assert.ok(matches.test(path))
    assert.equal(rule.rewrite(path), path)
    if (path.startsWith('/api/')) {
      assert.equal(matches.test(alias), paths.includes(alias))
    } else {
      assert.ok(matches.test(alias + '?from=test'))
      assert.equal(rule.rewrite(alias + '?from=test'), (paths.includes(alias) ? alias : path) + '?from=test')
    }
    assert.equal(matches.test(path + '-other'), false)
  }
  assert.throws(() => readBaits(''), /Missing/)
  assert.throws(() => readBaits('const BAITS: &[&str] = &["/ok", ""];'), /Invalid/)
})

test('Vite forwards root decoys and aliases before the API fallback without rewriting normal requests', async (t) => {
  const webRequire = createRequire(new URL('../../web/package.json', import.meta.url))
  const vite = await import(pathToFileURL(webRequire.resolve('vite')))
  const work = mkdtempSync(join(tmpdir(), 'rsctf-proxy-'))
  const root = join(work, 'web')
  const registry = join(work, 'src/controllers/honeypot.rs')
  mkdirSync(root)
  mkdirSync(join(work, 'src/controllers'), { recursive: true })
  writeFileSync(registry, 'const BAITS: &[&str] = &["/example.test", "/example/", "/api/own",];')
  const backend = createServer((req, res) => res.end(req.method + ' ' + req.url))
  let dev, front
  t.after(async () => {
    front?.close()
    await dev?.close()
    backend.close()
    rmSync(work, { recursive: true, force: true })
  })
  const listen = async (server) => {
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
    return 'http://127.0.0.1:' + server.address().port
  }
  const target = await listen(backend)
  dev = await vite.createServer({
    root, configFile: false, appType: 'custom', logLevel: 'error',
    plugins: [devHoneypots(target)],
    server: { middlewareMode: true, hmr: false, proxy: { '/api': { target, ws: true } } },
  })
  front = createServer(dev.middlewares)
  const origin = await listen(front)
  for (const [path, expected] of [
    ['/example.test', '/example.test'],
    ['/api/example.test?q=a%2Fb', '/example.test?q=a%2Fb'],
    ['/api/example/', '/example/'],
    ['/api/own', '/api/own'],
    ['/api/example.test/child', '/api/example.test/child'],
    ['/api/exampleXtest', '/api/exampleXtest'],
    ['/api/profile', '/api/profile'],
  ]) {
    assert.equal(await (await fetch(origin + path)).text(), 'GET ' + expected)
  }
  assert.equal(await (await fetch(origin + '/api/example.test', { method: 'POST' })).text(), 'POST /example.test')
  assert.equal((await fetch(origin + '/exampleXtest')).status, 404)
})
