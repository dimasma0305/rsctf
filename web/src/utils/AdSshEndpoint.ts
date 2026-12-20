/** Display only the advertised bastion. The web host may serve HTTP alone. */
export function sshCommand(challengeId: number | null, advertised?: string | null): string | null {
  const endpoint = advertised?.trim()
  const match = endpoint?.match(/^([a-z0-9][a-z0-9.-]*|\[[a-f0-9:]+\]):([0-9]{1,5})$/i)
  if (!match || Number(match[2]) < 1 || Number(match[2]) > 65535) return null
  return `ssh ${challengeId ?? '<challenge-id>'}@${match[1]} -p ${match[2]}`
}
