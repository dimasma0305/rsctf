import assert from 'node:assert/strict'
import test from 'node:test'
import { diagnosticText, parseDetail, resolveSiteCommand } from './ErrorInbox'

test('runtime telemetry accepts only closed lifecycle phase names', () => {
  const detail = (phase: string) => ({
    occurrences: [
      {
        id: 'safe-id',
        seen: 1,
        release: '1',
        gitSha: 'abc',
        context: {
          gameId: 58,
          challengeId: 953,
          operationId: 'operation',
          lifecyclePhase: phase,
        },
      },
    ],
    feedback: [],
    trend: [],
  })
  for (const phase of ['Create', 'Start', 'NetworkAttach']) {
    assert.equal(parseDetail(detail(phase)).occurrences[0].context.lifecyclePhase, phase)
  }
  assert.throws(() => parseDetail(detail('raw daemon error /private/path')))
})

test('trace shows only the selected occurrence and excludes participant text from the clipboard', () => {
  const id = '018f47d2-0c9a-4b31-8d1f-a1976639466f'
  const gitSha = 'a'.repeat(40)
  const site = '1234567890abcdef-42-8'
  const entry = {
    id,
    seen: 100,
    release: '0.1.229',
    gitSha,
    context: { gameId: 58, requestId: id, operationId: 'private', frames: [{ line: 42, column: 9 }] },
    trace: { method: 'POST', httpStatus: 503, elapsedMs: 240, retryAfterSeconds: 5, cause: 'Runtime', site },
  }
  const participant = { reference: id, seen: 110, trying: 'private details', expected: '', contactUser: 'private' }
  const response = {
    occurrences: [{ ...entry, id: 'newer', trace: undefined }, entry],
    feedback: [participant, { ...participant, reference: 'newer' }],
    trend: [],
  }
  const detail = parseDetail(response, id)
  assert.deepEqual(detail.occurrences, [entry])
  assert.deepEqual(detail.feedback, [participant])
  assert.throws(() => parseDetail(response, 'missing'))
  const selected = detail.occurrences[0]
  const copy = diagnosticText({ source: 'Api', code: 'ContainerRuntimeUnavailable' }, selected)
  assert.match(copy, /httpStatus 503/)
  assert.match(copy, /elapsedMs 240/)
  assert.match(copy, /Frame 42:9/)
  assert.doesNotMatch(copy, /private|contactUser|feedback/)
  assert.equal(resolveSiteCommand(selected), `python3 scripts/resolve-error-site.py ${gitSha} ${site}`)
  assert.equal(resolveSiteCommand({ ...selected, gitSha: 'untrusted' }), undefined)
})

test('admin UI locations are bounded, first party and omitted from copied traces', () => {
  const location = { file: 'web/src/pages/admin/games/[id]/Info.tsx', line: 42, column: 12, component: 'GameInfo' }
  const detail = (source: unknown) => parseDetail({
    occurrences: [{
      id: 'example', seen: 1, release: '1', gitSha: 'abc',
      context: { frames: [{ line: 9, column: 16, source }] },
    }],
    feedback: [],
    trend: [],
  })
  const occurrence = detail(location).occurrences[0]
  assert.deepEqual(occurrence.context.frames?.[0].source, location)
  const copied = diagnosticText({ source: 'Browser', code: 'ReactFailure' }, occurrence)
  assert.match(copied, /Frame 9:16/)
  assert.doesNotMatch(copied, /GameInfo|Info.tsx|web\/src|42:12/)
  for (const invalid of [
    { file: '/host/private.tsx' }, { file: 'web/src/pages/../secret.tsx' },
    { file: 'web/src/lib/creepjs/src/index.ts' }, { component: 'User<private>' },
    { line: 0 }, { column: -1 }, { code: 'secret' },
  ]) assert.throws(() => detail({ ...location, ...invalid }))
})

test('legacy occurrences remain readable and trace fields reject arbitrary content', () => {
  const entry = { id: 'example', seen: 1, release: '1', gitSha: 'abc', context: {} }
  const response = { occurrences: [entry], feedback: [], trend: [] }
  assert.deepEqual(parseDetail(response), response)
  for (const trace of [
    { method: 'PRIVATE' },
    { httpStatus: 403 },
    { elapsedMs: -2 },
    { retryAfterSeconds: 86_401 },
    { jobKind: 'something private' },
    { cause: 'raw error' },
    { site: 'src/private.rs:15' },
    { message: 'private' },
    { revision: 2.4 },
    { serviceId: -1 },
  ]) {
    assert.throws(() => parseDetail({ ...response, occurrences: [{ ...entry, trace }] }))
  }
})
