import { sha256 } from 'js-sha256'

// The same identifier is computed by the private build plugin. Include both
// the banner and the chunk hash, since either can change the coordinates.
export function uiAssetId(path: string): string | undefined {
  if (/^\/static\/(?:index\.)?[0-9a-f]{16}\.[a-z0-9]{8}\.js$/.test(path)) {
    return sha256(new TextEncoder().encode(path)).slice(0, 32)
  }
}

export interface BrowserFrame {
  line: number
  column: number
  assetId?: string
}

// Only repository-relative application modules can enter the private index.
export function isUiSource(file: string): boolean {
  return (
    file.length <= 160 &&
    /^web\/src\/(?:(?:components|hooks|pages|utils)\/(?:[\w[\]-]+\/)*[\w[\]-]+|App|Api|main)\.tsx?$/.test(file)
  )
}

export const isComponentName = (name: string) => /^[A-Z][a-zA-Z0-9_]{0,63}$/.test(name)
