import { ChallengeType, type DetailedGameInfoModel } from '@Api'

/** Target routing and API tunnel proof are independent reasons to use the event VPN. */
export function eventRequiresWireGuard(game?: Pick<DetailedGameInfoModel, 'vpnAccessRequired' | 'challenges'>): boolean {
  if (game?.vpnAccessRequired === true) return true
  // Reuse the server's participant-visible catalog from the shared game read.
  // A&D and KotH targets use the event network even when API proof is disabled.
  return Object.values(game?.challenges ?? {}).some(
    (challenges) =>
      Array.isArray(challenges) &&
      challenges.some(
        (challenge) =>
          challenge?.type === ChallengeType.AttackDefense || challenge?.type === ChallengeType.KingOfTheHill
      )
  )
}
