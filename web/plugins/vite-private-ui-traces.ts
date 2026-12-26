import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { decode } from '@jridgewell/sourcemap-codec'
import ts from 'typescript'
import type { Plugin } from 'vite'
import { isComponentName, isUiSource, uiAssetId } from '../src/utils/UiTrace'

export const manifestName = '.rsctf-ui-traces.json'
const maxBytes = 32 * 1024 * 1024
type Segment = [number, number, number, number, number, number, number]
type Source = { file: number; componentAt: (line: number, column: number) => number | undefined }
type ChunkMap = { sources: (string | null)[]; mappings: string }

// Only name a lexical owner that contains JSX. An ordinary utility has a
// source position but no component. Never use minifier or stack-frame names.
function sourcePositions(file: string, content: string, components: string[]): Source['componentAt'] {
  const tree = ts.createSourceFile(file, content, ts.ScriptTarget.Latest)
  const spans: { start: number; end: number; component: number }[] = []
  function hasJsx(node: ts.Node): boolean {
    if (ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node) || ts.isJsxFragment(node)) return true
    return ts.forEachChild(node, hasJsx) === true
  }
  function visit(node: ts.Node) {
    let name: string | undefined
    if (ts.isFunctionDeclaration(node) || ts.isClassDeclaration(node)) name = node.name?.text
    if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) {
      let init = node.initializer
      while (ts.isCallExpression(init) && /^(?:React\.)?(?:memo|forwardRef)$/.test(init.expression.getText(tree))) {
        if (!init.arguments.length) break
        init = init.arguments[0]
      }
      if (ts.isArrowFunction(init) || ts.isFunctionExpression(init)) name = node.name.text
    }
    if (name && isComponentName(name) && hasJsx(node)) {
      const component = components.push(name) // zero denotes no known component
      spans.unshift({ start: node.getStart(tree), end: node.end, component })
    }
    ts.forEachChild(node, visit)
  }
  if (file.endsWith('.tsx')) visit(tree)
  const starts = tree.getLineStarts()
  return (line, column) => {
    const offset = starts[line] + column
    if (!Number.isInteger(offset) || offset >= (starts[line + 1] ?? content.length)) return
    return spans.find((span) => span.start <= offset && offset < span.end)?.component ?? 0
  }
}

export class UiTraceIndex {
  readonly files: string[] = []
  readonly components: string[] = []
  readonly assets: Record<string, Segment[]> = {}
  private readonly modules = new Map<string, Source>()

  private source(root: string, directory: string, source: string | null) {
    if (!source || source.includes('\0') || source.includes('?') || source.includes('#')) return
    const absolute = path.resolve(directory, source)
    const file = 'web/' + path.relative(root, absolute).split(path.sep).join('/')
    if (!isUiSource(file)) return
    let info = this.modules.get(file)
    if (!info) {
      info = {
        file: this.files.push(file) - 1,
        componentAt: sourcePositions(file, readFileSync(absolute, 'utf8'), this.components),
      }
      this.modules.set(file, info)
    }
    return info
  }

  add(root: string, directory: string, name: string, map: ChunkMap, code: string, bannerLines: number) {
    const id = uiAssetId('/' + name)
    if (!id) return
    const modules = map.sources.map((source) => this.source(root, directory, source))
    if (!modules.some(Boolean)) return
    const lines = code.split(/\r\n?|\n|\u2028|\u2029/)
    const ranges: Segment[] = []
    for (const [line, segments] of decode(map.mappings).entries()) {
      const width = lines[line]?.length
      if (!width) continue
      for (const [index, segment] of segments.entries()) {
        if (segment.length === 1) continue
        const [start, source, originalLine, originalColumn] = segment
        const info = modules[source]
        if (!info) continue
        // Even an excluded vendor or unmapped segment ends the prior range.
        const end = Math.min(segments[index + 1]?.[0] ?? width, width)
        const component = info.componentAt(originalLine, originalColumn)
        if (end <= start || component === undefined) continue
        // All positions are one-based UTF-16, with an exclusive end column.
        ranges.push([line + 1 + bannerLines, start + 1, end + 1, info.file, originalLine + 1, originalColumn + 1, component])
      }
    }
    if (ranges.length) this.assets[id] = ranges
  }

  serialize(gitSha: string, release: string) {
    const { files, components, assets } = this
    const json = JSON.stringify({ gitSha, release, files, components, assets })
    if (!Object.keys(assets).length || !components.length || Buffer.byteLength(json) > maxBytes) {
      throw new Error('Missing or oversized private UI trace index')
    }
    return json
  }
}

export function privateUiTraces(banner: string, sha = 'unknown', version = 'unknown'): Plugin {
  let root: string
  let out: string
  let index: UiTraceIndex
  const prefix = banner + '\n'
  const bannerLines = prefix.split('\n').length - 1
  return {
    name: 'rsctf-private-ui-traces',
    enforce: 'post',
    configResolved(config) {
      root = config.root
      out = path.resolve(root, config.build.outDir)
      if (config.command === 'build' && path.relative(out, root).split(path.sep)[0] !== '..') {
        throw new Error('The UI trace index must be outside the public build directory')
      }
      if (config.command === 'build' && config.build.sourcemap !== 'hidden') {
        throw new Error('UI traces require private source maps')
      }
    },
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        index = new UiTraceIndex()
        for (const chunk of Object.values(bundle)) {
          if (chunk.type !== 'chunk' || !uiAssetId('/' + chunk.fileName)) continue
          const map = chunk.map
          if (!map) continue
          const directory = path.dirname(path.resolve(out, chunk.fileName))
          index.add(root, directory, chunk.fileName, map, chunk.code, bannerLines)
        }
        // Hidden maps have no public link, but would still be downloadable.
        // Only the reduced index survives the build.
        for (const name of Object.keys(bundle)) {
          if (name.endsWith('.map')) delete bundle[name]
        }
      },
    },
    writeBundle: {
      order: 'post',
      sequential: true,
      handler(_, bundle) {
        for (const chunk of Object.values(bundle)) {
          if (chunk.type !== 'chunk' || !uiAssetId('/' + chunk.fileName)) continue
          const target = path.resolve(out, chunk.fileName)
          // vite-plugin-banner runs after hashing and source map generation.
          // Refuse to publish misleading positions after any other rewrite.
          if (readFileSync(target, 'utf8') !== prefix + chunk.code) throw new Error('Unexpected UI bundle offset')
        }
        const files = readdirSync(out, { recursive: true, encoding: 'utf8' })
        if (files.some((file) => file.endsWith('.map') || file.endsWith(manifestName))) {
          throw new Error('Public frontend contains private debug artifacts')
        }
        writeFileSync(path.join(root, manifestName), index.serialize(sha.toLowerCase(), version.replace(/^v/, '')))
      },
    },
  }
}
