import type { AdTeamCellModel } from '@Api'

/** A hosted endpoint is published only when both halves are usable. */
export const serviceAddress = (service?: Pick<AdTeamCellModel, 'containerIp' | 'containerPort'>) => {
  const host = typeof service?.containerIp === 'string' ? service.containerIp.trim() : ''
  const port = service?.containerPort
  if (!host || /\s/.test(host) || !port || !Number.isInteger(port) || port < 1 || port > 65535) return undefined
  return `${host.includes(':') && !host.startsWith('[') ? `[${host}]` : host}:${port}`
}
