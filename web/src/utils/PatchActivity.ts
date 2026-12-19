export type ActivityCursor = { afterTick: number; afterTeam: number }

export function patchSearch(value: string, tickLabel: string, roundLabel = 'Round') {
  const query = value.trim()
  const match = /^(.+?)\s+(\d+)$/.exec(query)
  if (!match) return query
  const label = match[1].toLowerCase()
  return [tickLabel, roundLabel, 'Tick', 'Round'].some(item => item.toLowerCase() === label)
    ? match[2] : query
}
type Anonymous = { round: number; deployments: number }[]
type Named = {
  challenge: string
  shareDeployedZips?: boolean
  delayTicks: number
  items: { teamName: string; tick: number; deployments: number; zips?: string[] }[]
  next: ActivityCursor | null
}

const record = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === 'object' && !Array.isArray(v)
const positive = (v: unknown): v is number => typeof v === 'number' && Number.isSafeInteger(v) && v > 0
export const validDelay = (v: unknown): v is number => positive(v) && v <= 10_000
const publication = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

export function parsePatchActivity(data: unknown): Anonymous | Named | null {
  if (data === null) return null
  if (Array.isArray(data) && data.length <= 12 && data.every(
    row => record(row) && positive(row.round) && (row.deployments === 0 || positive(row.deployments))
  )) return data as Anonymous
  if (record(data) && typeof data.challenge === 'string' && validDelay(data.delayTicks)
    && (data.shareDeployedZips === undefined || typeof data.shareDeployedZips === 'boolean')
    && Array.isArray(data.items) && data.items.length <= 20 && data.items.every(
      row => record(row) && typeof row.teamName === 'string' && positive(row.tick) && positive(row.deployments)
        && (row.zips === undefined || (data.shareDeployedZips !== false && Array.isArray(row.zips) && row.zips.length <= Math.min(row.deployments, 20)
          && new Set(row.zips).size === row.zips.length
          && row.zips.every(id => typeof id === 'string' && publication.test(id))))
    ) && (data.next === null || (record(data.next) && positive(data.next.afterTeam) && positive(data.next.afterTick)))
  ) return data as Named
  throw new Error('Invalid patch activity')
}
