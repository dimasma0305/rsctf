import assert from 'node:assert/strict'
import { test } from 'node:test'
import { SubmissionType } from '../Api'
import { isAcceptedSolve } from '../components/competition/model'
import { validFlagProgress, flagProgressText } from './FlagProgress'
import { flagVerdictReducer } from './FlagVerdict'

test('flag progress validates untrusted counts and formats halves and thirds', () => {
  assert.equal(flagProgressText({ completed: 1, required: 2 }), '1/2')
  assert.equal(flagProgressText({ completed: 2, required: 3 }), '2/3')
  for (const value of [
    null,
    {},
    { completed: 1, required: 0 },
    { completed: 3, required: 2 },
    { completed: '1', required: 2 },
    { completed: 0.5, required: 2 },
    { completed: -1, required: 2 },
  ]) {
    assert.equal(validFlagProgress(value), null)
  }
})

test('partial success does not mark the challenge solved or show a full-score reward', () => {
  assert.equal(isAcceptedSolve({ type: SubmissionType.Partial }), false)
  assert.equal(isAcceptedSolve({ type: SubmissionType.Normal }), true)
  assert.deepEqual(flagVerdictReducer(null, { type: 'show', sequence: 1, result: 'Partial' }), {
    kind: 'success',
    sequence: 1,
    context: 'partial',
  })
})
