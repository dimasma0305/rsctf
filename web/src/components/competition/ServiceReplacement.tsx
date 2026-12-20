import { showNotification } from '@mantine/notifications'
import { createContext, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { type ScopedMutator, useSWRConfig } from 'swr'
import api from '@Api'
import { createOperationId, recoverAdServiceJob, waitForControlJob } from '@Utils/ControlJobs'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'
import { swrRequestPath } from '@Utils/ViewerIdentity'

type Replacement =
  | { kind: 'AdReset' | 'AdRollback' }
  | { kind: 'AdActivate'; revision: number; attempt: string }

export const DeploymentContext = createContext<{
  blockedBy?: string
  activatingRevision?: number
  deploy: (revision: number, attempt: string) => Promise<void>
} | null>(null)

export const revisionRoot = (gameId: number, challengeId: number) =>
  `/api/game/${gameId}/ad/challenges/${challengeId}/patch-revisions/`

// A rollback can make one revision inactive and another active. Refresh both
// saved and expanded builds without dropping the selected diff or ZIP draft.
function invalidateServiceBuilds(mutate: ScopedMutator, gameId: number, challengeId: number, serviceId: number) {
  const root = revisionRoot(gameId, challengeId)
  return mutate((key) => {
    const path = swrRequestPath(key)
    return !!path && path.startsWith(root) && path.includes(`/build?service=${serviceId}&commit=`)
  }, undefined, { revalidate: true })
}

interface Options {
  gameId: number
  challengeId: number
  serviceId?: number
  scope: string | null
  replacedAt: number | null
  blocked: boolean
  refresh: () => Promise<unknown>
}

// The card owns the job through revision switches and temporary endpoint
// withdrawal. The server still serializes all players and browser tabs.
export function useServiceReplacement({ gameId, challengeId, serviceId, scope, replacedAt, blocked, refresh }: Options) {
  const { t } = useTranslation()
  const { mutate } = useSWRConfig()
  const request = useRef<AbortController | null>(null)
  const [current, setCurrent] = useState<{ scope: string; action: Replacement } | null>(null)
  const replacing = current && current.scope === scope ? current.action : null
  // Only the owning finally block may release its slot. A newly selected
  // service can start immediately, even while the aborted request unwinds.
  useEffect(() => () => request.current?.abort(), [scope])

  // Ready builds stop polling. A teammate's publication or the end of a
  // server cooldown must refresh all open revisions. Local jobs refresh below.
  const previous = useRef<{ scope: string; replacedAt: number | null; blocked: boolean; local: boolean } | null>(null)
  useEffect(() => {
    const last = previous.current
    previous.current = scope ? { scope, replacedAt, blocked, local: !!replacing } : null
    if (!scope || !serviceId || last?.scope !== scope || replacing || last.local) return
    if (last.replacedAt !== replacedAt || (last.blocked && !blocked)) {
      void invalidateServiceBuilds(mutate, gameId, challengeId, serviceId).catch(() => {})
    }
  }, [scope, serviceId, replacedAt, blocked, replacing, mutate, gameId, challengeId])

  const replace = async (action: Replacement) => {
    if (!scope || !serviceId || (request.current && !request.current.signal.aborted)) return
    const controller = new AbortController()
    const { signal } = controller
    request.current = controller
    setCurrent({ scope, action })
    try {
      const operationId = createOperationId()
      let job
      try {
        if (action.kind === 'AdActivate') {
          job = (await api.game.activateAdPatch(
            gameId, challengeId, action.revision, serviceId, action.attempt, operationId, { signal }
          )).data
        } else {
          const submit = action.kind === 'AdRollback' ? api.game.gameAdRollbackService : api.game.gameAdResetService
          job = (await submit(gameId, serviceId, operationId, { signal })).data
        }
      } catch (error) {
        job = await recoverAdServiceJob(error, gameId, serviceId, operationId, action.kind, signal)
      }
      const completed = await waitForControlJob(
        job, signal, async (id, pollSignal) => (await api.game.gameAdResetJob(gameId, id, { signal: pollSignal })).data
      )
      if (signal.aborted) return
      if (completed.result?.reset === false) {
        showNotification({
          message: t('game.notification.ad.reset_finished.already_replaced', 'Another operation already replaced your service.'),
        })
      } else if (action.kind === 'AdActivate') {
        if (completed.result?.reset === true) {
          showSuccessMsg(t('game.notification.ad.deployed', 'Revision {{number}} deployed.', { number: action.revision }))
        }
      } else {
        showSuccessMsg(
          t('game.notification.ad.reset_finished.message', 'Your service has been rebuilt.'),
          action.kind === 'AdRollback'
            ? t('game.notification.ad.rollback_finished', 'Rollback finished')
            : t('game.notification.ad.reset_finished.title', 'Reset finished')
        )
      }
    } catch (error) {
      if (!signal.aborted) showErrorMsg(error, t)
    } finally {
      // A failed response can still mean the server accepted the operation.
      // A failed read must never turn a successful write into a second error.
      if (!signal.aborted) {
        // Only the service response owns rollback availability. A slow
        // history read must not delay recovery from a bad deployment.
        void invalidateServiceBuilds(mutate, gameId, challengeId, serviceId).catch(() => {})
        await refresh().catch(() => {})
      }
      if (request.current === controller) {
        request.current = null
        setCurrent(null)
      }
    }
  }
  return { replacing, replace }
}
