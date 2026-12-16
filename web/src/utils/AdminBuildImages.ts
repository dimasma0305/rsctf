export const ADMIN_BUILD_IMAGES_CACHE_KEY = '/api/admin/builds/images'
export const ADMIN_BUILD_STORAGE_CACHE_KEY = '/api/admin/builds/storage'

// Imports can put the entire pinned reference in both imageRef and digest.
const sha256Suffix = /(?:^|@)(sha256:[a-f0-9]{64})$/i

export const describeBuildImage = (imageRef?: string | null, digest?: string | null) => {
  const reference = imageRef || digest
  if (!reference) return null

  const pinned = sha256Suffix.exec(reference)
  const hash = pinned?.[1] ?? sha256Suffix.exec(digest ?? '')?.[1]
  return {
    reference,
    name: pinned ? reference.slice(0, pinned.index) : reference,
    shortDigest: hash ? `${hash.slice(0, 19)}…` : undefined,
    digest: hash,
  }
}

type CacheMutator = (key: string) => Promise<unknown> | unknown

export const refreshAdminBuildImageViews = async (mutate: CacheMutator): Promise<void> => {
  await Promise.all([mutate(ADMIN_BUILD_IMAGES_CACHE_KEY), mutate(ADMIN_BUILD_STORAGE_CACHE_KEY)])
}
