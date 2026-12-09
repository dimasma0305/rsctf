import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { adSubmissionBody, adSubmitCurl, adUnknownFlagsResponse } from './AdSubmissionExamples'

test('Toolkit curl body is valid JSON containing correctly formatted fake A&D flags', () => {
  const curl = adSubmitCurl('https://example.invalid/api/game/1/ad', 'FIXTURE')
  const lines = curl.split('\n')
  assert.equal(lines.length, 4)
  for (const line of lines.slice(0, 3)) assert.ok(line.endsWith(' \\'))
  const body = JSON.parse(lines[3].slice("  -d '".length, -1))
  assert.deepEqual(body, adSubmissionBody)
  const guide = readFileSync('../docs/players/attack-defense.md', 'utf8')
  const guideBody = guide.match(/-d '(\{"flags":\[.*\]\})'/)?.[1]
  assert.ok(guideBody, 'player guide contains the same copyable request')
  assert.deepEqual(JSON.parse(guideBody), body)
  for (const flag of body.flags) assert.match(flag, /^flag\{[A-Za-z0-9_-]{32}\}$/)
  assert.deepEqual(adUnknownFlagsResponse, {
    acceptedCount: 0,
    results: body.flags.map((flag: string) => ({ flag, status: 'wrong', flagPlantedAtRound: null, message: null })),
  })
})
