// Keep the original build context and file modes. The normal preview still
// checks the whole candidate against the current starter and edit policy.
export async function makePlaytestZip(starter: Blob, challengeId: number, directory?: string): Promise<File> {
  const { default: JSZip } = await import('jszip')
  const zip = await JSZip.loadAsync(await starter.arrayBuffer(), { checkCRC32: true })
  if (!zip.file('Dockerfile') || (directory && directory.split('/').some(part => !part || part === '.' || part === '..' || part.includes('\\')))) {
    throw new Error('Check the starter ZIP and editable directory.')
  }
  const path = (directory ? directory + '/' : '') + 'playtest-qa.txt'
  if (zip.files[path]) throw new Error('A test marker already exists in this starter.')
  zip.file(path, 'Playtest deployment check for challenge ' + challengeId + '\n', {
    createFolders: false,
    unixPermissions: 0o100644,
  })
  const blob = await zip.generateAsync({ type: 'blob', platform: 'UNIX', compression: 'DEFLATE' })
  return new File([blob], 'playtest-' + challengeId + '.zip', { type: 'application/zip' })
}
