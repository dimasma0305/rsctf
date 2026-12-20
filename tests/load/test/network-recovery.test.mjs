import assert from 'node:assert/strict'
import { once } from 'node:events'
import net from 'node:net'
import { test } from 'node:test'
import { setTimeout as pause } from 'node:timers/promises'
import { databaseLink } from '../architecture-runtime/database-link.mjs'

test('network recovery rejects other endpoints before opening a link', async () => {
  for (const endpoint of [
    'postgresql://127.0.0.1/production',
    'postgresql://example.invalid/rsctf_architecture_test',
    'postgresql://127.0.0.1:0/rsctf_architecture_test',
    'postgresql://127.0.0.1/rsctf_architecture_test?host=example.invalid',
    'postgresql://127.0.0.1/rsctf_architecture_test#other',
    'http://127.0.0.1/rsctf_architecture_test',
  ]) {
    await assert.rejects(databaseLink(new URL(endpoint)), /plain disposable loopback/)
  }
})

test('a partition retains the upstream connection until cleanup', { timeout: 5000 }, async () => {
  const server = net.createServer()
  const signal = AbortSignal.timeout(3000)
  let link, client, backend
  try {
    server.listen(0, '127.0.0.1')
    await once(server, 'listening', { signal })
    const original = new URL(`postgresql://127.0.0.1:${server.address().port}/rsctf_architecture_test`)
    link = await databaseLink(original)
    assert.notEqual(original.port, link.url.port)
    assert.equal(Number(original.port), server.address().port)
    const connected = once(server, 'connection', { signal })
    client = net.createConnection(Number(link.url.port), link.url.hostname)
    backend = (await connected)[0]
    backend.resume()
    const reply = once(client, 'data', { signal })
    backend.write('ready')
    assert.equal((await reply)[0].toString(), 'ready')
    assert.equal(link.pause(), 1)
    assert.throws(() => link.pause(), /active database link/)
    const closed = once(client, 'close', { signal })
    client.destroy()
    await closed
    await pause(50)
    assert.equal(backend.destroyed, false)
    const released = once(backend, 'close', { signal })
    await link.close()
    link = undefined
    await released
  } finally {
    client?.destroy()
    backend?.destroy()
    await link?.close()
    server.close()
  }
})
