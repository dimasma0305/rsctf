/** Project a resource event to a closed set of fields. No URLs in the wire model. */
export type AssetKind = 'script' | 'style' | 'image' | 'font' | 'other'
export type AssetDetails = {
  assetKind: AssetKind
  sameOrigin?: boolean
  hashedStaticAsset?: boolean
  extensionOrigin?: boolean
}

export type BrowserAsset = {
  details: AssetDetails
  dynamic: boolean
  // Local correlation only. Drop credentials, query strings and fragments.
  identity?: string
}

export function classifyAsset(assetKind: AssetKind, raw?: string, dynamic = false): BrowserAsset {
  const asset: BrowserAsset = { details: { assetKind }, dynamic }
  if (!raw || raw.length > 4096) return asset
  try {
    const url = new URL(raw, window.location.href)
    const sameOrigin = url.origin === window.location.origin
    asset.details.sameOrigin = sameOrigin
    asset.details.extensionOrigin = /^(chrome|moz|safari-web)-extension:$/.test(url.protocol)
    asset.details.hashedStaticAsset = sameOrigin && /^\/static\/(?:[\w.-]+[.-])?[\w-]{8}\.[\w]+$/.test(url.pathname)
    if (/^https?:$/.test(url.protocol)) asset.identity = url.origin + url.pathname
  } catch {
    // Retain just the resource kind.
  }
  return asset
}

export function resourceFailure(target: EventTarget | null): BrowserAsset | undefined {
  if (!(target instanceof Element)) return
  const source = target.getAttribute('src') || target.getAttribute('href') || undefined
  switch (target.localName) {
    case 'script':
      return classifyAsset('script', source)
    case 'img':
      return classifyAsset('image', (target as HTMLImageElement).currentSrc || source)
    case 'link': {
      const link = target as HTMLLinkElement
      if (link.relList.contains('modulepreload')) return classifyAsset('script', source, true)
      if (link.relList.contains('stylesheet') || link.as === 'style') return classifyAsset('style', source)
      if (link.relList.contains('icon') || link.as === 'image') return classifyAsset('image', source)
      if (link.as === 'script' || link.as === 'font') return classifyAsset(link.as, source)
      return classifyAsset('other', source)
    }
    default:
      return source ? classifyAsset('other', source) : undefined
  }
}

/** Vite may deliver the same failed import through a link, its preload event,
 * a React boundary and an unhandled rejection. Use the URL only as a local key. */
export function failedImport(error: unknown, vite = false): BrowserAsset | undefined {
  try {
    const message = error instanceof Error ? error.message.slice(0, 4096) : ''
    if (!vite && !/^(Failed to fetch dynamically imported module|Importing a module script failed|error loading dynamically imported module|Unable to preload CSS)/i.test(message))
      return
    const url = message.match(/https?:\/\/[^\s"']+|\/static\/[\w.-]+/)?.[0]
    return classifyAsset(/preload CSS/i.test(message) ? 'style' : 'script', url, true)
  } catch {
    return vite ? classifyAsset('script', undefined, true) : undefined
  }
}
