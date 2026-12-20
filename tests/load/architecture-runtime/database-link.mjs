// Only the disposable architecture database is reachable. This fixture never
// decodes, stores or logs data. Pausing a link keeps the server-side lease
// alive while the RSCTF network process stops receiving replies.
import assert from 'node:assert/strict'
import net from 'node:net'

export function requireDisposableDatabase(database) {
  assert.ok(database instanceof URL && ['postgres:', 'postgresql:'].includes(database.protocol)
    && database.hostname === '127.0.0.1' && database.pathname === '/rsctf_architecture_test'
    && database.port !== '0' && !database.search && !database.hash,
    'use a plain disposable loopback URL for rsctf_architecture_test')
}

export async function databaseLink(database) {
  requireDisposableDatabase(database)
  let paused = false
  const pairs = new Set()
  const server = net.createServer(client => {
    if (paused || pairs.size >= 64) return client.destroy()
    const backend = net.createConnection({ host: '127.0.0.1', port: Number(database.port || 5432) })
    const pair = { client, backend }
    pairs.add(pair)
    const close = () => {
      if (paused) return
      pairs.delete(pair)
      client.destroy()
      backend.destroy()
    }
    for (const socket of [client, backend]) {
      socket.on('error', close)
      socket.on('close', close)
    }
    client.pipe(backend)
    backend.pipe(client)
  })
  await new Promise((resolve, reject) => {
    server.once('error', reject)
    server.listen(0, '127.0.0.1', resolve)
  })
  const url = new URL(database)
  url.port = String(server.address().port)
  return {
    url,
    pause() {
      assert.ok(!paused && pairs.size > 0, 'expected an active database link')
      paused = true
      for (const { client, backend } of pairs) {
        client.unpipe(backend)
        backend.unpipe(client)
        client.pause()
        backend.pause()
      }
      return pairs.size
    },
    async close() {
      paused = true
      const stopped = new Promise(resolve => server.close(resolve))
      for (const { client, backend } of pairs) {
        client.destroy()
        backend.destroy()
      }
      pairs.clear()
      await stopped
    },
  }
}
