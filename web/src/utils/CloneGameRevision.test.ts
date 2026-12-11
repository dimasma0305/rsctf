import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import test from 'node:test'

test('clone requests carry both source revisions observed by the organizer', () => {
  const clone = readFileSync(resolve(process.cwd(), 'src/components/admin/CloneGameModal.tsx'), 'utf8')

  assert.match(clone, /expectedSourceRevision: revisions\.source/)
  assert.match(clone, /expectedChallengeRevision: revisions\.challenges/)
  assert.match(clone, /sessionStorage\.setItem\(CLONE_OPERATION_KEY/)
  assert.match(clone, /sourceRevision: revisions\.source/)
  assert.match(clone, /challengeRevision: revisions\.challenges/)
  assert.match(clone, /useEditGetGame\(gameId, .*needsDetail\)/)
  assert.doesNotMatch(clone, /expected(?:Source|Challenge)Revision: [^\n]*\?\? 0/)
  assert.match(clone, /clearCloneOperation\(operationOwner, operationId\)/)
})
