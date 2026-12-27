import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { teamPageCount, teamPageKey } from './TeamPaging'
import { eventTeamCapacity, teamLimitReached } from './TeamPolicy'

const api = readFileSync('src/Api.ts', 'utf8')
const config = readFileSync('src/hooks/useConfig.ts', 'utf8')
const settings = readFileSync('src/pages/admin/Settings.tsx', 'utf8')
const teams = readFileSync('src/pages/Teams.tsx', 'utf8')

test('organizers can disable player team creation without hiding team joins', () => {
  assert.equal((api.match(/allowTeamCreation\?: boolean/g) ?? []).length, 2)
  assert.match(config, /allowTeamCreation: true/)
  assert.match(settings, /checked=\{accountPolicy\?\.allowTeamCreation \?\? true\}/)
  assert.match(settings, /allowTeamCreation: e\.currentTarget\.checked/)
  assert.match(teams, /const allowTeamCreation = config\.allowTeamCreation !== false/)
  assert.match(teams, /\{allowTeamCreation && \(\s*<Button[\s\S]*data-guide="team-create"/)
  assert.match(teams, /data-guide="team-join"/)
  assert.doesNotMatch(teams, /teamsOwned|disallowCreate/)
  assert.match(teams, /\{allowTeamCreation && \(\s*<TeamCreateModal/)
})

test('membership limits count all teams, including legacy accounts over the cap', () => {
  assert.equal(teamLimitReached(9, 10), false)
  assert.equal(teamLimitReached(10, 10), true)
  assert.equal(teamLimitReached(102, 10), true)
  assert.equal(teamLimitReached(10, undefined), false)
  assert.equal(teamLimitReached(undefined, 10), false)
  assert.equal((teams.match(/disabled=\{atTeamLimit\}/g) ?? []).length, 2)
  assert.match(teams, /membershipNotice=\{membershipNotice\}/)
})

test('the event limit applies to participants and never exceeds a full roster', () => {
  assert.equal(eventTeamCapacity(0), 100)
  assert.equal(eventTeamCapacity(1), 1)
  assert.equal(eventTeamCapacity(5), 5)
  assert.equal(eventTeamCapacity(200), 100)
})

test('player team, enrollment and roster pages stay reachable beyond 100 records', () => {
  assert.equal(teamPageCount(0), 1)
  assert.equal(teamPageCount(100), 1)
  assert.equal(teamPageCount(101), 2)
  assert.equal(teamPageCount(305), 4)
  for (const path of ['/api/team', '/api/team/selector', '/api/team/42', '/api/game/9/check']) {
    assert.equal(teamPageKey(path, 1), path)
    assert.deepEqual(teamPageKey(path, 2), [path, { offset: 100 }])
    assert.deepEqual(teamPageKey(path, 4), [path, { offset: 300 }])
  }
})
