import { ClientError } from '@Utils/Shared'
import { sha256Digest } from './Sha256'

const INVALID_DATA = 'Data to encrypt cannot be empty'
const INVALID_KEY = 'Invalid public key'
const KEY_AGREEMENT = 'X25519'
const CIPHER = 'AES-GCM'

type Buffer = Uint8Array<ArrayBuffer>

const makeBuffer = (input: number | ArrayBuffer): Buffer => new Uint8Array(input as any)
const b64Encode = (base64: string): Buffer =>
  base64 ? Uint8Array.from(atob(base64), (c) => c.charCodeAt(0)) : makeBuffer(0)
const b64Decode = (bytes: Buffer): string => btoa(String.fromCharCode(...bytes))

async function encryptData(plainTextBytes: Buffer, recipientPublicKeyBase64: string): Promise<Buffer> {
  if (!plainTextBytes || plainTextBytes.length === 0) {
    throw new Error(INVALID_DATA)
  }
  if (!recipientPublicKeyBase64) {
    throw new Error(INVALID_KEY)
  }

  const recipientPublicKeyBytes = b64Encode(recipientPublicKeyBase64)
  if (recipientPublicKeyBytes.length !== 32) {
    throw new Error(INVALID_KEY)
  }

  const subtle = window.crypto.subtle

  const recipientPublicKeyCryptoKey = await subtle.importKey('raw', recipientPublicKeyBytes, KEY_AGREEMENT, true, [])

  const ephemeralKeyPair = (await subtle.generateKey(KEY_AGREEMENT, true, ['deriveBits'])) as CryptoKeyPair
  const ephemeralPublicKeyBytes = makeBuffer(await subtle.exportKey('raw', ephemeralKeyPair.publicKey!))
  const sharedSecret = await subtle.deriveBits(
    { name: KEY_AGREEMENT, public: recipientPublicKeyCryptoKey },
    ephemeralKeyPair.privateKey!,
    256
  )

  const aesKeyBytes = await sha256Digest(sharedSecret)
  const aesKeyCryptoKey = await subtle.importKey('raw', aesKeyBytes, { name: CIPHER, length: 256 }, false, [
    'encrypt',
  ])

  const nonce = crypto.getRandomValues(makeBuffer(12))
  const ciphertextBytes = makeBuffer(
    await subtle.encrypt({ name: CIPHER, iv: nonce, tagLength: 128 }, aesKeyCryptoKey, plainTextBytes)
  )

  const result = makeBuffer(ephemeralPublicKeyBytes.length + nonce.length + ciphertextBytes.length)
  result.set(ephemeralPublicKeyBytes, 0)
  result.set(nonce, ephemeralPublicKeyBytes.length)
  result.set(ciphertextBytes, ephemeralPublicKeyBytes.length + nonce.length)

  return result
}

export const webCryptoAvailable = typeof window !== 'undefined' && !!window.crypto?.subtle

export async function encryptApiData(
  t: (key: string) => string,
  plainText: string,
  publicKey?: string | null
): Promise<string> {
  if (!publicKey) {
    return plainText
  }

  if (!webCryptoAvailable) {
    const title = t('common.error.encryption_failed.title')
    const message = t('common.error.encryption_failed.not_secure_contexts')
    console.error(title, message)
    throw new ClientError(title, message)
  }

  try {
    const plainTextBytes = new TextEncoder().encode(plainText)
    const encryptedBytes = await encryptData(plainTextBytes, publicKey)
    return b64Decode(encryptedBytes)
  } catch (error) {
    const title = t('common.error.encryption_failed.title')
    const message = t('common.error.encryption_failed.need_upgrade')
    console.error(title, message, error)
    throw new ClientError(title, message)
  }
}
