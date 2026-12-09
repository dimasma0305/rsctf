import { type AdStateModel, type ChallengeInfoModel, ChallengeType } from '@Api'

/** Unknown/incomplete state must not advertise a patch method as available. */
export function eventSshEnabled(
  challenges: Pick<ChallengeInfoModel, 'id' | 'type'>[],
  state?: Pick<AdStateModel, 'services'>
): boolean | undefined {
  const ad = challenges.filter((challenge) => challenge.type === ChallengeType.AttackDefense)
  if (!state || !ad.length) return undefined
  const services = ad.map((challenge) => state.services.find((service) => service.challengeId === challenge.id))
  if (services.some((service) => service && (service.selfHosted || service.zipPatchEnabled === false))) return true
  if (services.every((service) => service?.zipPatchEnabled === true && !service.selfHosted)) return false
  return undefined
}
