import { createUuid } from '@Utils/Uuid'

// Keep the original build context and file modes. The normal preview still
// checks the whole candidate against the current starter and edit policy.
export async function makePlaytestZip(starter: Blob, challengeId: number, directory?: string, marker?: string): Promise<File> {
  const { default: JSZip } = await import('jszip')
  const zip = await JSZip.loadAsync(await starter.arrayBuffer(), { checkCRC32: true })
  if (!zip.file('Dockerfile') || (directory && directory.split('/').some(part => !part || part === '.' || part === '..' || part.includes('\\')))) {
    throw new Error('Check the starter ZIP and editable directory.')
  }
  const path = (directory ? directory + '/' : '') + 'playtest-qa.txt'
  if (zip.files[path]) throw new Error('A test marker already exists in this starter.')
  // A repeated playtest must change the source tree to enqueue a fresh build.
  zip.file(path, marker ?? `Playtest deployment check for challenge ${challengeId} (${createUuid()})\n`, {
    createFolders: false,
    unixPermissions: 0o100644,
  })
  const blob = await zip.generateAsync({ type: 'blob', platform: 'UNIX', compression: 'DEFLATE' })
  return new File([blob], 'playtest-' + challengeId + '.zip', { type: 'application/zip' })
}
