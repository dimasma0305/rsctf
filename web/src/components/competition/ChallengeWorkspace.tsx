import { createContext, useContext, useLayoutEffect, useMemo, type PropsWithChildren } from 'react'
import { useLocation } from 'react-router'
import { useViewerIdentity } from '@Utils/ViewerIdentity'
import type { PatchDrafts } from './AdPatchPreviewPanel'

export interface ReportDraft {
  trying: string
  expected: string
  contact: boolean
  operation?: string
}

interface Workspace {
  team?: string
  reports: Map<string, ReportDraft>
  uploads: PatchDrafts['uploads']
  search: string
}

const WorkspaceContext = createContext<Workspace | null>(null)

// Keep files in this tab only, above the route remount but inside the viewer
// boundary. Leaving the event drops the entire workspace, including large ZIPs.
export function ChallengeWorkspace({ children }: PropsWithChildren) {
  const { scope } = useViewerIdentity()
  const { pathname } = useLocation()
  const game = /^\/games\/(\d+)(?:\/|$)/.exec(pathname)?.[1]
  const workspace = useMemo<Workspace>(() => ({ uploads: new Map(), reports: new Map(), search: '' }), [game, scope])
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
    if (workspace.team !== scope) workspace.reports.clear()
    workspace.team = scope
    workspace.uploads = drafts.uploads
  }, [workspace, drafts, scope, resolved])
  return drafts
}

export const useChallengeWorkspace = () => useContext(WorkspaceContext)
