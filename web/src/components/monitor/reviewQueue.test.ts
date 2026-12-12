import assert from 'node:assert/strict'
import test from 'node:test'
import { ParticipationStatus, type SuspicionRecordResult } from '../../Api'
import { initialFilters, latestSignal, reviewQueue } from './reviewQueue'

const accepted = ParticipationStatus.Accepted
const statuses = new Map<ParticipationStatus, { title: string }>([[accepted, { title: 'Diterima' }]])
const emptyQuery = { freeText: '', filters: [] }
const north: SuspicionRecordResult = {
  teamId: 7,
  teamName: 'North Star',
  status: accepted,
  score: 80,
  band: 'evidenced',
  events: [{ type: 'SharedIP' }, { type: 'SharedIP' }],
}

test('band counts reflect search, participation and exact signal, but ignore the active band', () => {
  const teams: SuspicionRecordResult[] = [
    north,
    { ...north, teamId: 70, teamName: 'North Bay', score: 95, band: 'investigate' },
    { ...north, teamId: 71, status: ParticipationStatus.Suspended },
    { ...north, teamId: 72, events: [{ type: 'SharedIPRange' }] },
    { ...north, teamId: 73, teamName: 'South' },
  ]
  const query = { freeText: 'NoRtH', filters: [] }
  const filters = { ...initialFilters, status: accepted, signal: 'SharedIP' }
  const queue = reviewQueue(teams, query, { ...filters, band: 'investigate' }, statuses)
  assert.deepEqual(queue.results, [teams[1]])
  assert.equal(queue.total, 2)
  assert.deepEqual(
    [...queue.counts],
    [
      ['evidenced', 1],
      ['investigate', 1],
    ]
  )
  assert.deepEqual(reviewQueue(teams, query, filters, statuses).results, [north, teams[1]])
})

test('team numbers match exact team IDs in plain and structured searches', () => {
  const teams = [north, { ...north, teamName: 'Harbor #70', teamId: 70, participationId: 7 }]
  const byNumber = { freeText: '#7', filters: [] }
  const byField = { freeText: '', filters: [{ field: 'team', value: '#7' }] }
  for (const query of [byNumber, byField]) {
    assert.deepEqual(reviewQueue(teams, query, initialFilters, statuses).results, [north])
  }
})

test('combined searches accept displayed signal and status labels and enforce the score threshold', () => {
  const teams = [north, { ...north, teamId: 8, score: 79 }, { ...north, teamId: 9, events: [] }]
  const search = (field: string, value: string) =>
    reviewQueue(
      teams,
      {
        freeText: 'shared ip',
        filters: [
          { field: 'status', value: 'diterima' },
          { field, value },
        ],
      },
      initialFilters,
      statuses
    ).results
  assert.deepEqual(search('score', '80'), [north])
  assert.deepEqual(search('score', '80points'), [])
  assert.deepEqual(search('challenge', 'north'), [])
})

test('a retired signal stays selectable after refresh until the reviewer clears it', () => {
  const teams = [{ teamId: 8, events: [{ type: 'IPMismatch' }, { type: 'IPMismatch' }] }, { teamId: 9 }]
  const queue = reviewQueue(teams, emptyQuery, { ...initialFilters, signal: 'SharedIP' }, statuses)
  assert.equal(queue.total, 0)
  assert.deepEqual(queue.results, [])
  assert.deepEqual(queue.signals, [
    { value: 'IPMismatch', label: 'IP Mismatch' },
    { value: 'SharedIP', label: 'Shared IP' },
  ])
  const cleared = reviewQueue(teams, emptyQuery, { ...initialFilters, band: 'clean' }, statuses)
  assert.deepEqual(cleared.results, teams)
  assert.equal(cleared.counts.get('clean'), 2)
})

test('latest signal uses event time within the selected type without reordering evidence', () => {
  const events = [
    { eventId: 1, type: 'SharedIP', time: 30 },
    { eventId: 2, type: 'IPMismatch', time: 40 },
    { eventId: 3, type: 'SharedIP', time: 20 },
    { eventId: 4, type: 'SharedIP' },
  ]
  assert.equal(latestSignal({ events }, 'SharedIP')?.eventId, 1)
  assert.equal(latestSignal({ events }, null)?.eventId, 2)
  assert.equal(latestSignal({ events }, 'SharedIPRange'), undefined)
  assert.equal(latestSignal({}, null), undefined)
  assert.deepEqual(
    events.map((event) => event.eventId),
    [1, 2, 3, 4]
  )
})
