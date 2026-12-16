import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

/** Read the Rust literal array once at startup. Never silently proxy a partial inventory.
 * @param {string} source
 */
export function readBaits(source) {
  const literal = /const\s+BAITS\s*:\s*&\[&str\]\s*=\s*&(\[[\s\S]*?\])\s*;/.exec(source)?.[1]
  if (!literal) throw new Error('Missing Rust honeypot inventory')
  const paths = JSON.parse(literal.replace(/,\s*\]$/, ']'))
  if (!Array.isArray(paths) || !paths.length || paths.some((p) => typeof p !== 'string' || !/^\/(?!\/)[^?#\s]+$/.test(p))) {
    throw new Error('Invalid Rust honeypot inventory')
  }
  return /** @type {string[]} */ (paths)
}

/** @param {string[]} paths @param {string} target */
export function baitProxy(paths, target) {
  const routes = new Map(paths.map((path) => [path, path]))
  for (const path of paths) {
    if (!path.startsWith('/api/') && !routes.has('/api' + path)) routes.set('/api' + path, path)
  }
  const escaped = [...routes.keys()].map((path) => path.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  return {
    [`^(?:${escaped.join('|')})(?:\\?|$)`]: {
      target,
      /** @param {string} url */
      rewrite(url) {
        const path = url.split('?', 1)[0]
        return (routes.get(path) ?? path) + url.slice(path.length)
      },
    },
  }
}

/** @param {string} target @returns {import('vite').Plugin} */
export function devHoneypots(target) {
  return {
    name: 'rsctf-dev-honeypots',
    apply: 'serve',
    configureServer(server) {
      const file = resolve(server.config.root, '../src/controllers/honeypot.rs')
      const paths = readBaits(readFileSync(file, 'utf8'))
      // Vite takes the first matching rule. Only exact registered aliases
      // precede the general API proxy. All other paths keep their own policy.
      const options = server.config.server
      options.proxy = { ...baitProxy(paths, target), ...options.proxy }
      server.watcher.add(file).on('change', (changed) => {
        if (resolve(changed) === file) void server.restart()
      })
    },
  }
}
