import { encode } from '@jridgewell/sourcemap-codec'
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { UiTraceIndex } from '../../plugins/vite-private-ui-traces'
import { uiAssetId } from './UiTrace'

test('private UI index offsets the banner, distinguishes chunks and omits vendor and source text', () => {
  const root = mkdtempSync(join(tmpdir(), 'ui-index-'))
  try {
    mkdirSync(join(root, 'src/components'), { recursive: true })
    writeFileSync(join(root, 'src/components/Card.tsx'), [
      'function Card() {',
      '  const handler = () => privateData()',
      '  return <button onClick={handler}>Secret text</button>',
      '}',
      'const Header = memo(() => <div />)',
      'function helper() { return 1 }',
    ].join('\n'))
    const index = new UiTraceIndex()
    const name = 'static/79eca180086bb030.i72mmxs8.js'
    const second = 'static/79eca180086bb030.b1awiajc.js'
    const sources = ['../../src/components/Card.tsx', '../../node_modules/private/package.ts']
    const mappings = encode([[[0, 0, 1, 2], [3, 1, 10, 1], [5, 0, 4, 23], [7], [8, 0, 5, 0]]])
    index.add(root, join(root, 'build/static'), name, { sources, mappings }, '0123456789', 7)
    index.add(root, join(root, 'build/static'), second, {
      sources, mappings: encode([[[0, 0, 4, 22]]]),
    }, '012', 7)
    assert.deepEqual(index.files, ['web/src/components/Card.tsx'])
    assert.deepEqual(index.components, ['Card', 'Header'])
    assert.deepEqual(index.assets[uiAssetId('/' + name) ?? ''], [
      [8, 1, 4, 0, 2, 3, 1],
      [8, 6, 8, 0, 5, 24, 2],
      [8, 9, 11, 0, 6, 1, 0],
    ])
    assert.deepEqual(index.assets[uiAssetId('/' + second) ?? ''], [[8, 1, 4, 0, 5, 23, 2]])
    assert.doesNotMatch(index.serialize('a'.repeat(40), '1.0.0'), /private|Secret|helper|handler|\.js|sourcesContent/)
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})
