// Mirrors the hard roster cap. The server enforces it on every new membership.
export const MAX_TEAM_MEMBERS = 100

export const teamLimitReached = (total?: number, limit?: number) =>
  total !== undefined && limit !== undefined && total >= limit

export const eventTeamCapacity = (limit?: number) =>
  limit === undefined || limit === 0 ? MAX_TEAM_MEMBERS : Math.min(limit, MAX_TEAM_MEMBERS)
