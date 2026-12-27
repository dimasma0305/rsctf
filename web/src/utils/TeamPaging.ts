// Matches the bounded team and member pages returned by the team API.
const TEAM_PAGE_SIZE = 100

export const teamPageKey = (path: string, page: number) =>
  page > 1 ? ([path, { offset: (page - 1) * TEAM_PAGE_SIZE }] as const) : path

export const teamPageCount = (total?: number) => Math.max(1, Math.ceil((total ?? 0) / TEAM_PAGE_SIZE))
