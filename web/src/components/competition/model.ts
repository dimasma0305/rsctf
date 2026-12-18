import { ChallengeType, SubmissionType, type ChallengeInfo, type ChallengeItem } from '@Api'

export type ChallengeView = 'globe' | 'list' | 'cards'
export type ChallengeSort = 'name' | 'score' | 'solves'

export const resolveChallengeView = (value: unknown, fallback: ChallengeView = 'cards'): ChallengeView =>
  value === 'globe' || value === 'list' || value === 'cards' ? value : fallback

export const matchesChallengeSearch = (
  challenge: Pick<ChallengeInfo, 'id' | 'title' | 'category'>,
  search: string,
  categoryLabel = challenge.category as string
) => {
  const normalize = (value: string) => value.normalize('NFKD').replace(/\p{M}/gu, '').toLocaleLowerCase()
  const text = normalize(`${challenge.title} ${challenge.id} ${challenge.category} ${categoryLabel}`)
  return normalize(search)
    .trim()
    .split(/\s+/)
    .every((word) => text.includes(word))
}

export const isLiveChallenge = (challenge: Pick<ChallengeInfo, 'type'>) =>
  challenge.type === ChallengeType.AttackDefense || challenge.type === ChallengeType.KingOfTheHill

export const isAcceptedSolve = (solve: Pick<ChallengeItem, 'type'> | undefined) =>
  solve !== undefined && solve.type !== SubmissionType.Unaccepted && solve.type !== SubmissionType.Partial

export const sortChallenges = (challenges: readonly ChallengeInfo[], sort: ChallengeSort) =>
  [...challenges].sort((a, b) => {
    // Live-engine challenges have no comparable static point or solve total.
    if (sort !== 'name') {
      const liveDifference = Number(isLiveChallenge(a)) - Number(isLiveChallenge(b))
      if (liveDifference) return liveDifference
      if (!isLiveChallenge(a)) {
        const difference = sort === 'score' ? b.score - a.score : b.solved - a.solved
        if (difference) return difference
      }
    }
    return a.title.localeCompare(b.title) || a.id - b.id
  })

export const challengePage = <T>(items: readonly T[], page: number, size: number) => {
  const pageSize = Math.max(1, Math.floor(size) || 1)
  const pages = Math.max(1, Math.ceil(items.length / pageSize))
  const current = Math.min(pages, Math.max(1, Math.floor(page) || 1))
  return { current, pages, items: items.slice((current - 1) * pageSize, current * pageSize) }
}

export const projectSpherePoint = (x: number, y: number, z: number, yaw: number, pitch: number) => {
  const rotatedX = x * Math.cos(yaw) + z * Math.sin(yaw)
  const rotatedZ = z * Math.cos(yaw) - x * Math.sin(yaw)
  return {
    x: rotatedX,
    y: y * Math.cos(pitch) - rotatedZ * Math.sin(pitch),
    z: y * Math.sin(pitch) + rotatedZ * Math.cos(pitch),
  }
}

export const normalizeGlobeAngle = (angle: number) => {
  const turn = Math.PI * 2
  return ((angle % turn) + turn) % turn
}

export interface GlobeRotation {
  yaw: number
  pitch: number
}

const horizonPosition = (index: number) => {
  const x = index % 2 === 0 ? -0.45 : 0.45
  const y = -0.76 + Math.floor(index / 2) * 0.2
  return { x, y, z: Math.sqrt(Math.max(0, 1 - x * x - y * y)) }
}

// Center the target in the visible half of the planet, not below its cropped equator.
export const focusHorizonNode = (index: number): GlobeRotation => {
  const { x, y, z } = horizonPosition(index)
  return {
    yaw: normalizeGlobeAngle(-Math.atan2(x, z)),
    pitch: normalizeGlobeAngle(Math.asin(y) - Math.asin(-0.48)),
  }
}

export const interpolateGlobeRotation = (from: GlobeRotation, to: GlobeRotation, progress: number): GlobeRotation => {
  const t = Math.min(1, Math.max(0, progress))
  const eased = 1 - (1 - t) ** 3
  const angle = (start: number, end: number) => {
    const shortest = normalizeGlobeAngle(end - start + Math.PI) - Math.PI
    return normalizeGlobeAngle(start + shortest * eased)
  }
  return { yaw: angle(from.yaw, to.yaw), pitch: angle(from.pitch, to.pitch) }
}

// Pins start on the visible upper hemisphere. The navigator retains every action
// when rotation carries a pin behind the horizon or too close to a clipped edge.
export const projectHorizonNode = (index: number, yaw: number, pitch = 0) => {
  const { x, y, z } = horizonPosition(index)
  const point = projectSpherePoint(x, y, z, yaw, pitch)
  return {
    x: 50 + point.x * 43,
    y: 50 + point.y * 43,
    visible: point.z >= 0 && Math.abs(point.x) <= 0.72 && point.y >= -0.82 && point.y <= -0.12,
  }
}
