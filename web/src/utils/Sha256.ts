import { sha256 } from 'js-sha256'

/** HTTP origins can expose getRandomValues without exposing SubtleCrypto. */
export const sha256Digest = async (bytes: ArrayBuffer | Uint8Array<ArrayBuffer>): Promise<ArrayBuffer> => {
  const subtle = globalThis.crypto?.subtle
  if (typeof subtle?.digest === 'function') return subtle.digest('SHA-256', bytes)
  return sha256.arrayBuffer(bytes)
}

/** Keep stored operation signatures identical across origins and browser upgrades. */
export const jsonSha256 = async (value: unknown): Promise<string> => {
  const digest = await sha256Digest(new TextEncoder().encode(JSON.stringify(value)))
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, '0')).join('')
}
