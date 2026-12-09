import assert from 'node:assert/strict'
import test from 'node:test'
import { type AdStateModel, ChallengeType } from '@Api'
import { eventSshEnabled } from './AdToolkitAccess'

const challenges = [1, 2].map((id) => ({ id, type: ChallengeType.AttackDefense }))
const state = (services: AdStateModel['services']) => ({ services })
const zip = { adTeamServiceId: 11, challengeId: 1, selfHosted: false, zipPatchEnabled: true }

test('Toolkit hides SSH for ZIP-only events and preserves SSH for hosted and self-hosted events', () => {
  assert.equal(eventSshEnabled(challenges, state([zip, { ...zip, challengeId: 2 }])), false)
  assert.equal(eventSshEnabled(challenges, state([zip, { ...zip, challengeId: 2, zipPatchEnabled: false }])), true)
  assert.equal(eventSshEnabled(challenges, state([zip, { ...zip, challengeId: 2, selfHosted: true }])), true)
})

test('Toolkit does not advertise SSH for missing or incomplete event capabilities', () => {
  assert.equal(eventSshEnabled(challenges), undefined)
  assert.equal(eventSshEnabled(challenges, state([zip])), undefined)
  assert.equal(eventSshEnabled(challenges, state([{ ...zip, zipPatchEnabled: undefined }])), undefined)
  assert.equal(eventSshEnabled([], state([zip])), undefined)
})
