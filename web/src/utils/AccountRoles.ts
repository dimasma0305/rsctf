import { Role } from '@Api'

type AccountRole = Role | undefined | null

export const isPlatformAdmin = (role: AccountRole) => role === Role.Admin || role === Role.SuperAdmin

export const roleLabel = (role: AccountRole) => (role === Role.SuperAdmin ? 'Super Admin' : role)

export const canEditAccount = (actor: AccountRole, target: AccountRole, own: boolean) => {
  if (!isPlatformAdmin(actor) || !target) return false
  if (own) return actor === target
  return target !== Role.SuperAdmin && (actor === Role.SuperAdmin || target !== Role.Admin)
}

export const canSelectRole = (actor: AccountRole, target: AccountRole, own: boolean, next: Role) => {
  if (!canEditAccount(actor, target, own)) return false
  if (own) return next === target || (actor === Role.SuperAdmin && next === Role.Admin)
  return actor === Role.SuperAdmin || !isPlatformAdmin(next)
}

export const canSendSetup = (actor: AccountRole, target: AccountRole, own: boolean) =>
  canEditAccount(actor, target, own) && target !== Role.Banned && !own
