import { mdiAlertCircle, mdiCheckCircle, mdiClockOutline, mdiCloseCircle, mdiHelpCircle, mdiRestart } from '@mdi/js'
import type { AdTeamCellModel, AdTeamRowModel } from '@Api'

// Maps an A&D check status to its color, icon and short label — the single
// source of truth for how a service's health reads across the whole console.
export const statusMeta = (s?: string | null): { color: string; icon: string; label: string } => {
  switch (s) {
    case 'AdminReset':
      return { color: 'blue', icon: mdiRestart, label: 'SLA exempt' }
    case 'Checking':
      return { color: 'blue', icon: mdiClockOutline, label: 'Checking' }
    case 'Ok':
      return { color: 'teal', icon: mdiCheckCircle, label: 'Ok' }
    case 'Mumble':
      return { color: 'yellow', icon: mdiAlertCircle, label: 'Mumble' }
    case 'Offline':
      return { color: 'red', icon: mdiCloseCircle, label: 'Offline' }
    case 'InternalError':
      return { color: 'gray', icon: mdiHelpCircle, label: 'Error' }
    default:
      return { color: 'gray', icon: mdiHelpCircle, label: '—' }
  }
}

export type AdOpsHealthFilter = '' | 'attention' | 'Ok' | 'Mumble' | 'Offline' | 'InternalError' | 'Checking' | 'AdminReset' | 'unchecked'

export const matchesAdOpsHealth = (cell: AdTeamCellModel | undefined, filter: AdOpsHealthFilter) => {
  if (!filter) return true
  if (filter === 'attention') return !['Ok', 'Checking', 'AdminReset'].includes(cell?.lastCheckStatus ?? '')
  if (filter === 'unchecked') return !cell?.lastCheckStatus
  return cell?.lastCheckStatus === filter
}

// Team filters only inspect the loaded snapshot. Never issue one read per cell.
export const filterAdOpsTeams = (
  teams: AdTeamRowModel[],
  challengeIds: number[],
  search: string,
  health: AdOpsHealthFilter
) => {
  const query = search.trim().toLowerCase()
  return teams.filter(
    (team) =>
      team.teamName.toLowerCase().includes(query) &&
      (!health ||
        challengeIds.some((id) =>
          matchesAdOpsHealth(
            team.services.find((cell) => cell.challengeId === id),
            health
          )
        ))
  )
}
