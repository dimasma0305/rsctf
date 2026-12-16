import assert from 'node:assert/strict'
import test from 'node:test'
import JSZip from 'jszip'
import { makePlaytestZip } from './AdPlaytestPatch'

test('Playtest adds only a non-executable marker to a complete starter', async () => {
  const original = new JSZip()
  original.file('Dockerfile', 'FROM scratch\n')
  original.file('run.sh', '#!/bin/sh\n', { unixPermissions: 0o100755 })
  original.file('contracts/Setup.sol', '// protected')
  const blob = await original.generateAsync({ type: 'blob', platform: 'UNIX' })
  for (const directory of [undefined, 'contracts']) {
    const file = await makePlaytestZip(blob, 1, directory)
    const zip = await JSZip.loadAsync(await file.arrayBuffer())
    const path = directory ? 'contracts/playtest-qa.txt' : 'playtest-qa.txt'
    const next = await JSZip.loadAsync(await (await makePlaytestZip(blob, 1, directory)).arrayBuffer())
    assert.notEqual(await next.file(path)?.async('string'), await zip.file(path)?.async('string'))
    assert.deepEqual(Object.keys(zip.files).sort(), [...Object.keys(original.files), path].sort())
    assert.equal(zip.file(path)?.unixPermissions, 0o100644)
    assert.equal(zip.file('run.sh')?.unixPermissions, 0o100755)
    assert.equal(await zip.file('contracts/Setup.sol')?.async('string'), '// protected')
    await assert.rejects(makePlaytestZip(file, 1, directory), /already exists/)
  }
})
