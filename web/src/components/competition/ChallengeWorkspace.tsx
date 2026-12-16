import { createContext, useContext, useLayoutEffect, useMemo, type PropsWithChildren } from 'react'
import { useLocation } from 'react-router'
import { useViewerIdentity } from '@Utils/ViewerIdentity'
import type { PatchDrafts } from './AdPatchPreviewPanel'

export const reportTextLimit = 500
export interface ReportDraft {
  trying: string
  expected: string
  contact: boolean
  operation?: string
}

interface Workspace {
  viewer: string | null
  team?: string
  reports: Map<string, ReportDraft>
  uploads: PatchDrafts['uploads']
  search: string
}

const WorkspaceContext = createContext<Workspace | null>(null)

// One bounded, tab-local record. Do not serialize the workspace (it also
// owns File objects). Restore only after both viewer and roster resolve.
const reportStorage = 'rsctf:challenge-reports:v1'
function restoreReports(workspace: Workspace) {
  try {
    const value = sessionStorage.getItem(reportStorage)
    if (!value) return
    const saved = JSON.parse(value)
    if (saved.viewer !== workspace.viewer || saved.team !== workspace.team ||
        !Array.isArray(saved.reports) || saved.reports.length > 20) {
      sessionStorage.removeItem(reportStorage)
      return
    }
    for (const row of saved.reports) {
      if (!Array.isArray(row)) continue
      const [key, draft] = row
      if (typeof key !== 'string' || typeof draft?.trying !== 'string' || draft.trying.length > reportTextLimit ||
          typeof draft.expected !== 'string' || draft.expected.length > reportTextLimit || typeof draft.contact !== 'boolean') continue
      workspace.reports.set(key, {
        trying: draft.trying, expected: draft.expected, contact: draft.contact,
        operation: typeof draft.operation === 'string' && /^[a-f0-9-]{36}$/i.test(draft.operation) ? draft.operation : undefined,
      })
    }
  } catch { /* Storage may be disabled. The in-memory draft still works. */ }
}

export function saveReports({ viewer, team, reports }: Workspace) {
  if (!viewer?.startsWith('user:') || !team) return
  try {
    if (!reports.size) sessionStorage.removeItem(reportStorage)
    else sessionStorage.setItem(reportStorage, JSON.stringify({ viewer, team, reports: [...reports].slice(-20) }))
  } catch { /* Continue with in-memory drafts. */ }
}

// Keep files in this tab only, above the route remount but inside the viewer
// boundary. Leaving the event drops the entire workspace, including large ZIPs.
export function ChallengeWorkspace({ children }: PropsWithChildren) {
  const { scope } = useViewerIdentity()
  const { pathname } = useLocation()
  const game = /^\/games\/(\d+)(?:\/|$)/.exec(pathname)?.[1]
  const workspace = useMemo<Workspace>(() => ({ viewer: scope, uploads: new Map(), reports: new Map(), search: '' }), [game, scope])
  useLayoutEffect(() => {
    if (game && scope !== 'anonymous') return
    try { sessionStorage.removeItem(reportStorage) } catch { /* storage unavailable */ }
  }, [game, scope])
  return <WorkspaceContext.Provider value={workspace}>{children}</WorkspaceContext.Provider>
}

export function usePatchDrafts(scope: string, resolved: boolean) {
  const workspace = useContext(WorkspaceContext)
  // Unlock input belongs only to the current page. Never retain it on navigation.
  const drafts = useMemo<PatchDrafts>(() => ({
    scope,
    flags: new Map(),
    uploads: resolved && workspace?.team === scope ? workspace.uploads : new Map(),
  }), [workspace, scope, resolved])
  useLayoutEffect(() => {
    if (!workspace || !resolved) return
    if (workspace.team !== scope) {
      workspace.reports.clear()
      workspace.team = scope
      if (workspace.viewer?.startsWith('user:')) restoreReports(workspace)
    }
    workspace.uploads = drafts.uploads
  }, [workspace, drafts, scope, resolved])
  return drafts
}

export const useChallengeWorkspace = () => useContext(WorkspaceContext)
