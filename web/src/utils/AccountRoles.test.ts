import assert from 'node:assert/strict'
import test from 'node:test'
import { Role } from '../Api'
import { canEditAccount, canSelectRole, canSendSetup, isPlatformAdmin } from './AccountRoles'

test('privileged controls require a signed-in administrator and protect peers', () => {
  for (const actor of [undefined, null, Role.Banned, Role.User, Role.Monitor]) {
    assert.equal(isPlatformAdmin(actor), false)
    assert.equal(canEditAccount(actor, Role.User, false), false)
    assert.equal(canSendSetup(actor, Role.Admin, false), false)
  }
  for (const actor of [Role.Admin, Role.SuperAdmin]) {
    assert.equal(isPlatformAdmin(actor), true)
    assert.equal(canEditAccount(actor, Role.SuperAdmin, false), false)
    assert.equal(canSendSetup(actor, Role.SuperAdmin, false), false)
    assert.equal(canSendSetup(actor, actor, true), false)
    assert.equal(canSendSetup(actor, Role.Banned, false), false)
    assert.equal(canSendSetup(actor, Role.User, false), true)
    assert.equal(canSendSetup(actor, Role.Admin, false), actor === Role.SuperAdmin)
    assert.equal(canSelectRole(actor, Role.User, false, Role.Admin), actor === Role.SuperAdmin)
    assert.equal(canSelectRole(actor, Role.User, false, Role.SuperAdmin), actor === Role.SuperAdmin)
    assert.equal(canSelectRole(actor, Role.Admin, false, Role.User), actor === Role.SuperAdmin)
    assert.equal(canSelectRole(actor, actor, true, Role.User), false)
  }
  assert.equal(canSelectRole(Role.Admin, Role.Admin, true, Role.SuperAdmin), false)
  assert.equal(canSelectRole(Role.SuperAdmin, Role.SuperAdmin, true, Role.Admin), true)
})
