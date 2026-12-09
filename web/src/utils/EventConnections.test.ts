import assert from 'node:assert/strict'
import test from 'node:test'
import { ChallengeType } from '@Api'
import { eventRequiresWireGuard } from './EventConnections'

test('private A&D and KotH targets require WireGuard independently of API proof', () => {
  for (const type of [ChallengeType.AttackDefense, ChallengeType.KingOfTheHill]) {
    for (const vpnAccessRequired of [false, true, undefined]) {
      assert.equal(eventRequiresWireGuard({ vpnAccessRequired, challenges: { Web: [{ id: 1, type }] } }), true)
    }
  }
})

test('ordinary, unavailable and empty challenge catalogs do not advertise an event VPN', () => {
  assert.equal(eventRequiresWireGuard(), false)
  assert.equal(eventRequiresWireGuard({ vpnAccessRequired: false }), false)
  assert.equal(eventRequiresWireGuard({ challenges: {} }), false)
  assert.equal(eventRequiresWireGuard({ challenges: { Web: [] } }), false)
  assert.equal(eventRequiresWireGuard({
    vpnAccessRequired: false,
    challenges: { Web: [{ id: 1, type: ChallengeType.StaticAttachment }] },
  }), false)
})

test('explicit API proof still requires WireGuard without private targets', () => {
  assert.equal(eventRequiresWireGuard({ vpnAccessRequired: true }), true)
})

test('mixed-format events advertise the VPN from any visible category', () => {
  assert.equal(eventRequiresWireGuard({ vpnAccessRequired: false, challenges: {
    Web: [{ id: 1, type: ChallengeType.StaticAttachment }],
    Blockchain: [{ id: 2, type: ChallengeType.AttackDefense }],
  } }), true)
})
