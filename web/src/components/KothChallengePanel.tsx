import { Button, Progress, Text } from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiApi, mdiCheck, mdiCrown, mdiRefresh } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import { CompetitionPanelHeader } from '@Components/competition/CompetitionPanelHeader'
import { CompetitionValue } from '@Components/competition/CompetitionValue'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import {
  claimPlayerCredentialOperation,
  clearPlayerCredentialOperation,
  ownsPlayerCredentialResult,
  parsePlayerCredentialRevision,
  playerCredentialOperationStorageKey,
  playerCredentialOperationWasRejected,
  playerCredentialRevisionSignalKey,
  playerCredentialStorage,
  publishPlayerCredentialRevision,
  withPlayerCredentialLock,
} from '@Utils/PlayerCredentialOperations'
import { showErrorMsg } from '@Utils/Shared'
import { useViewerIdentity } from '@Utils/ViewerIdentity'
import {
  isKothResetTransition,
  kothConfirmationProgress,
  maxKothCooldownTicks,
  visibleKothControlStatus,
} from '@Utils/kothLifecycle'
import { CompletionPollSWRConfig, jitterPollingDelay, useCompletionPolling } from '@Hooks/useCompletionPolling'
import type { KothLifecycleFields, KothScoreboardModel } from '@Hooks/useGame'
import api, { ContentType } from '@Api'
import panel from '@Styles/CompetitionPanel.module.css'
import classes from '@Styles/KothChallengePanel.module.css'

const KOTH_POLL_INTERVAL_MS = 5_000

// These KotH-only shapes are not in the generated SDK yet, so the two direct
// endpoints remain typed locally.
interface KothTokenModel {
  round: number
  token: string | null
  status: 'warmup' | 'no-cycle-token' | 'ready'
  revision: number
}

interface KothTokenMutationResultModel extends KothTokenModel {
  operationId: string
  recoveryExpiresAt: number
}

interface KothHillStateModel extends KothLifecycleFields {
  round: number
  ip: string | null
  port: number | null
  claimSource: 'Api' | 'Marker' | string
  holderParticipationId: number | null
  holderTeamName: string | null
  isYou: boolean
  claimConfirmationTicks: number
  cycleTicks: number
  eligibleNow: boolean
  isYouCooldown: boolean
  status: string | null
  checkedAt: number | null
}

interface KothChallengePanelProps {
  gameId: number
  challengeId: number
  active: boolean
}

/** Abort the one request owned by a modal key when that modal closes. */
const useAbortableApiRead = <T,>(enabled: boolean) => {
  const pending = useRef<AbortController | null>(null)

  useEffect(() => {
    if (!enabled) {
      pending.current?.abort()
      pending.current = null
    }
    return () => {
      pending.current?.abort()
      pending.current = null
    }
  }, [enabled])

  return useCallback(async (path: string) => {
    pending.current?.abort()
    const controller = new AbortController()
    pending.current = controller
    try {
      const response = await api.request<T>({ path, method: 'GET', format: 'json', signal: controller.signal })
      return assertJsonResponse(response)
    } finally {
      if (pending.current === controller) pending.current = null
    }
  }, [])
}

/**
 * Per-challenge King of the Hill status block. Mirrors the layout of
 * <see cref="AdChallengePanel"/> but for the shared hill model:
 *   - the hill IP:port (one shared container per challenge — copy-button so the
 *     player can drop it straight into curl);
 *   - the team's exact cycle capability or event-stable arena capability;
 *   - marker-holder state, or the Leaderboard play model;
 *   - the latest functional verdict on the hill.
 *
 * Each key uses a completion-scheduled five-second cadence so the holder and
 * status update without overlapping slow requests or SWR's error retries.
 */
export const KothChallengePanel: FC<KothChallengePanelProps> = ({ gameId, challengeId, active }) => {
  const { t } = useTranslation()
  const { scope } = useViewerIdentity()
  const modals = useModals()
  const [rotating, setRotating] = useState(false)
  const rotatingRef = useRef(false)
  const responseGeneration = useRef(0)

  // The Token endpoint requires player auth (cookie session). The token is
  // scoped to this hill. Marker tokens rotate per crown cycle; Leaderboard
  // capabilities remain stable for the event unless the player rotates one.
  const enabled = active && gameId > 0 && challengeId > 0

  useEffect(() => {
    rotatingRef.current = false
    responseGeneration.current += 1
    setRotating(false)
  }, [challengeId, enabled, gameId, scope])
  const tokenKey = enabled ? `/api/game/${gameId}/ad/koth/${challengeId}/token` : null
  const stateKey = enabled ? `/api/game/${gameId}/ad/koth/${challengeId}/state` : null
  const tokenFetcher = useAbortableApiRead<KothTokenModel>(enabled)
  const stateFetcher = useAbortableApiRead<KothHillStateModel>(enabled)
  const {
    data: tokenData,
    error: tokenError,
    isValidating: tokenValidating,
    mutate: mutateToken,
  } = useSWR<KothTokenModel>(tokenKey, tokenFetcher, CompletionPollSWRConfig)
  const {
    data: stateData,
    error: stateError,
    isValidating: stateValidating,
    mutate: mutateState,
  } = useSWR<KothHillStateModel>(stateKey, stateFetcher, CompletionPollSWRConfig)
  // One bounded read of the shared board (deduped with the scoreboard page) so the
  // panel can show the hill's current field-best scoring multiplier.
  const scoreboardKey = enabled ? `/api/game/${gameId}/ad/koth/scoreboard` : null
  const { data: scoreboardData } = useSWR<KothScoreboardModel>(scoreboardKey, {
    revalidateOnFocus: false,
    dedupingInterval: 60_000,
  })
  const hillNormalization = scoreboardData?.hills.find((hill) => hill.challengeId === challengeId)

  useEffect(() => {
    if (typeof window === 'undefined' || !enabled) return
    const signalKey = playerCredentialRevisionSignalKey(gameId, 'koth-api', challengeId)
    const onStorage = (event: StorageEvent) => {
      if (event.key !== signalKey) return
      const signal = parsePlayerCredentialRevision(event.newValue)
      if (!signal || signal.revision <= (tokenData?.revision ?? 0)) return
      responseGeneration.current += 1
      void mutateToken()
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [challengeId, enabled, gameId, mutateToken, tokenData?.revision])
  useCompletionPolling({
    key: tokenKey ?? '',
    phase: 'open',
    enabled,
    data: tokenData,
    error: tokenError,
    isValidating: tokenValidating,
    mutate: mutateToken,
    successDelay: () => jitterPollingDelay(KOTH_POLL_INTERVAL_MS),
  })
  useCompletionPolling({
    key: stateKey ?? '',
    phase: 'open',
    enabled,
    data: stateData,
    error: stateError,
    isValidating: stateValidating,
    mutate: mutateState,
    successDelay: () => jitterPollingDelay(KOTH_POLL_INTERVAL_MS),
  })

  const resetPhase = stateData?.resetPhase ?? 'Active'
  const isResetting = (stateData?.cycleNumber ?? 0) > 0 && isKothResetTransition(resetPhase)
  const displayedStatus = visibleKothControlStatus(stateData?.status, resetPhase)
  const [confirmationCurrent, confirmationRequired] = kothConfirmationProgress(
    stateData?.provisionalConfirmationTicks,
    stateData?.claimConfirmationTicks
  )
  const cooldown = stateData?.cooldownParticipants ?? []
  const isApiArena = stateData?.claimSource === 'Api'

  const confirmRotation = () => {
    modals.openConfirmModal({
      title: t('game.content.koth.rotate_capability_title', 'Rotate arena capability?'),
      children: (
        <Text size="sm">
          {t(
            'game.content.koth.rotate_capability_warning',
            'The old token stops scoring immediately. Your settled RSCTF points remain, but you must reconnect to the arena with the new token.'
          )}
        </Text>
      ),
      labels: {
        confirm: t('game.button.koth.rotate_capability', 'Rotate token'),
        cancel: t('common.cancel', 'Cancel'),
      },
      confirmProps: { color: 'orange' },
      onConfirm: async () => {
        if (rotatingRef.current) return
        rotatingRef.current = true
        setRotating(true)
        const generation = ++responseGeneration.current
        const storage = playerCredentialStorage()
        const operationKey = playerCredentialOperationStorageKey(scope, gameId, 'koth-api', challengeId)
        try {
          const result = await withPlayerCredentialLock(operationKey, async () => {
            const operation = claimPlayerCredentialOperation(storage, operationKey, tokenData?.revision ?? 0, 'rotate')
            try {
              const response = await api.request<KothTokenMutationResultModel>({
                path: `/api/game/${gameId}/ad/koth/${challengeId}/token`,
                method: 'POST',
                body: {
                  operationId: operation.operationId,
                  expectedRevision: operation.expectedRevision,
                },
                type: ContentType.Json,
                format: 'json',
              })
              if (!ownsPlayerCredentialResult(storage, operationKey, operation, response.data)) {
                throw new Error('A stale KotH credential response was ignored')
              }
              clearPlayerCredentialOperation(storage, operationKey, operation.operationId)
              publishPlayerCredentialRevision(
                storage,
                playerCredentialRevisionSignalKey(gameId, 'koth-api', challengeId),
                {
                  operationId: response.data.operationId,
                  revision: response.data.revision,
                }
              )
              return response.data
            } catch (error) {
              if (playerCredentialOperationWasRejected(error)) {
                clearPlayerCredentialOperation(storage, operationKey, operation.operationId)
              }
              throw error
            }
          })
          if (generation !== responseGeneration.current) return
          await mutateToken(result, { revalidate: false })
          showNotification({
            color: 'teal',
            icon: <Icon path={mdiCheck} size={1} />,
            message: t(
              'game.notification.koth.capability_rotated',
              'Arena capability rotated. Reconnect with the new token.'
            ),
          })
        } catch (error) {
          await mutateToken().catch(() => undefined)
          showErrorMsg(error, t)
        } finally {
          rotatingRef.current = false
          setRotating(false)
        }
      },
    })
  }

  // Loading: neither came back yet → show a single spinner so the modal
  // doesn't flash empty.
  if (!tokenData && !stateData) {
    if (tokenError || stateError) {
      return (
        <StatusAlert
          tone="error"
          action={
            <Button
              variant="default"
              leftSection={<Icon path={mdiRefresh} size={0.75} aria-hidden="true" />}
              onClick={() => {
                void mutateToken()
                void mutateState()
              }}
            >
              {t('common.button.retry', 'Retry')}
            </Button>
          }
        >
          {t('game.content.koth.live_load_error', 'The live hill information could not be loaded.')}
        </StatusAlert>
      )
    }
    return <LoadingState />
  }

  const tokenLabel = isApiArena
    ? t('game.content.koth.your_arena_capability', 'Your arena capability')
    : t('game.content.koth.your_token_short', 'Your cycle token')
  const phaseColor = resetPhase === 'Failed' ? 'var(--app-danger-text)' : 'var(--app-warning-text)'
  const cycleProgress =
    !isApiArena &&
    !isResetting &&
    (stateData?.cycleNumber ?? 0) > 0 &&
    stateData?.cycleTick != null &&
    stateData.cycleTicks != null &&
    stateData.cycleTicks > 0
      ? Math.max(0, Math.min(100, (stateData.cycleTick / stateData.cycleTicks) * 100))
      : null

  return (
    <div className={panel.root}>
      {(tokenError || stateError) && (
        <StatusAlert
          tone="warning"
          action={
            <Button
              variant="subtle"
              leftSection={<Icon path={mdiRefresh} size={0.75} aria-hidden="true" />}
              onClick={() => {
                if (tokenError) void mutateToken()
                if (stateError) void mutateState()
              }}
            >
              {t('common.button.retry', 'Retry')}
            </Button>
          }
        >
          {t('game.content.koth.live_partial_error', 'Some live hill information could not be refreshed.')}
        </StatusAlert>
      )}
      <div className={panel.section}>
        <CompetitionPanelHeader
          title={isApiArena ? t('game.content.koth.api_arena', 'Leaderboard') : t('game.content.koth.hill', 'The hill')}
          icon={isApiArena ? mdiApi : mdiCrown}
          status={displayedStatus}
          score={hillNormalization && {
            label: t('game.content.koth.multiplier_badge', {
              defaultValue: 'Score ×{{multiplier}}',
              multiplier: (hillNormalization.settledMultiplier ?? 1).toFixed(2),
            }),
            help: t('game.content.koth.multiplier_tooltip', {
              defaultValue:
                'Scoring multiplier: the field’s best local average on this hill is {{best}}, so every team’s hill score is scaled ×{{multiplier}} (cap ×{{cap}}) before hill weights combine the hills. It changes as the field improves.',
              best: (hillNormalization.settledFieldBest ?? 0).toFixed(1),
              multiplier: (hillNormalization.settledMultiplier ?? 1).toFixed(2),
              cap: scoreboardData?.maxFieldBestMultiplier ?? 4,
            }),
          }}
        />
        {!isApiArena && stateData?.holderTeamName && (
          <Text size="sm" fw={600} c={stateData.isYou ? 'var(--app-accent-text)' : 'var(--app-text-primary)'}>
            {stateData.isYou
              ? t('game.content.koth.you_hold_it', 'You are the confirmed king')
              : t('game.content.koth.holder', {
                  team: stateData.holderTeamName,
                  defaultValue: 'Confirmed king: {{team}}',
                })}
          </Text>
        )}
        {!isApiArena && stateData?.provisionalClaimantTeamName && (
          <Text size="sm" c="var(--app-warning-text)">
            {t('game.content.koth.provisional_holder', {
              team: stateData.provisionalClaimantTeamName,
              current: confirmationCurrent,
              required: confirmationRequired,
              defaultValue: 'Provisional: {{team}} · {{current}}/{{required}}',
            })}
          </Text>
        )}

        {isApiArena ? (
          <>
            <div className={panel.row}>
              <Text className={panel.label}>
                {t('game.content.koth.api_persistent_arena', 'Persistent arena · health supervised')}
              </Text>
              {isResetting && (
                <Text size="sm" c={phaseColor} fw={600}>
                  {t('game.content.koth.api_recovery_phase', {
                    phase: resetPhase,
                    defaultValue: 'Health recovery: {{phase}}',
                  })}
                </Text>
              )}
            </div>
            <Text className={`${panel.divider} ${panel.label}`} role="status">
              {t(
                'game.content.koth.api_play',
                'Every team can score in each challenge-native wave. Complete a fresh run through the challenge’s documented actions; RSCTF awards 95% from performance relative to that wave’s best result and 5% for its first-place Crown. Failed hacking attempts are not negative points, and an absent team receives zero.'
              )}
            </Text>
          </>
        ) : (stateData?.cycleNumber ?? 0) > 0 || stateData?.nextResetTicks != null || isResetting ? (
          <div className={`${panel.divider} ${panel.row}`}>
            {(stateData?.cycleNumber ?? 0) > 0 && (
              <Text className={panel.value}>
                {t('game.content.koth.cycle_number', {
                  cycle: stateData?.cycleNumber ?? 0,
                  defaultValue: 'Cycle {{cycle}}',
                })}
              </Text>
            )}
            {(stateData?.cycleNumber ?? 0) > 0 && stateData?.cycleTick != null && stateData?.cycleTicks != null && (
              <Text className={panel.value}>
                {t('game.content.koth.cycle_tick', {
                  tick: stateData.cycleTick,
                  total: stateData.cycleTicks,
                  defaultValue: 'Tick {{tick}}/{{total}}',
                })}
              </Text>
            )}
            {isResetting ? (
              <Text size="sm" c={phaseColor} fw={600}>
                {t('game.content.koth.reset_phase', {
                  phase: resetPhase,
                  defaultValue: 'Reset: {{phase}}',
                })}
              </Text>
            ) : stateData?.nextResetTicks != null ? (
              <Text className={`${panel.label} ${classes.countdown}`}>
                {t('game.content.koth.next_reset', {
                  count: stateData.nextResetTicks,
                  defaultValue: stateData.nextResetTicks === 1 ? 'Reset in 1 tick' : 'Reset in {{count}} ticks',
                })}
              </Text>
            ) : null}
          </div>
        ) : null}
        {cycleProgress !== null && (
          <Progress size="sm" value={cycleProgress} color="var(--app-action-fill)" aria-hidden="true" />
        )}
      </div>

      {isResetting && (
        <StatusAlert tone={resetPhase === 'Failed' ? 'error' : 'warning'} variant="light" p="xs" hideIcon>
          <Text size="sm">
            {t(
              'game.content.koth.reset_pause',
              isApiArena
                ? 'The arena failed health supervision and is being rebuilt. Recovery time is excluded from scoring; your event token remains valid.'
                : 'The hill is being rebuilt and checked. Reset/readiness time is excluded from scoring.'
            )}
          </Text>
        </StatusAlert>
      )}

      {!isApiArena && cooldown.length > 0 && (
        <StatusAlert tone={stateData?.isYouCooldown ? 'warning' : 'info'} variant="light" p="xs" hideIcon>
          <Text size="sm">
            {stateData?.isYouCooldown
              ? t('game.content.koth.cooldown_you', {
                  count: maxKothCooldownTicks(cooldown),
                  defaultValue:
                    'Champion cooldown: your team cannot reach or claim this hill for {{count}} more tick(s). The tick is removed from your eligible denominator.',
                })
              : t('game.content.koth.cooldown_teams', {
                  teams: cooldown.map((entry) => entry.teamName).join(', '),
                  count: maxKothCooldownTicks(cooldown),
                  defaultValue: 'Champion cooldown: {{teams}} · {{count}} tick(s) remaining.',
                })}
          </Text>
        </StatusAlert>
      )}

      <div className={panel.section}>
        {stateData?.ip && (
          <CompetitionValue
            label={t('game.content.ad.target', 'Target')}
            value={`${stateData.ip}:${stateData.port ?? ''}`}
            displayValue={stateData.port ? `${stateData.ip}:${stateData.port}` : stateData.ip}
            copyLabel={t('game.tooltip.copy.target', 'Copy hill address')}
          />
        )}
        {tokenData?.status === 'ready' && tokenData.token ? (
          <CompetitionValue
            sensitive
            label={tokenLabel}
            value={tokenData.token}
            copyLabel={
              isApiArena
                ? t('game.tooltip.copy.koth_api_token', 'Copy this capability — paste it as the arena’s only login value')
                : t('game.tooltip.copy.koth_token', 'Copy this hill’s capability — write it into /koth/king on this hill')
            }
          />
        ) : (
          <div className={panel.field}>
            <Text className={panel.label}>{tokenLabel}</Text>
            {!tokenData && <Text size="sm">{t('game.content.koth.token_loading', 'loading…')}</Text>}
            {tokenData?.status === 'warmup' && (
              <Text size="sm">{t('game.content.koth.warmup', 'Game hasn’t started ticking yet')}</Text>
            )}
            {tokenData?.status === 'no-cycle-token' && (
              <Text size="sm" c="var(--app-warning-text)">
                {isResetting
                  ? t('game.content.koth.token_preparing', 'Preparing the capability for this crown cycle…')
                  : isApiArena
                    ? t('game.content.koth.no_api_token', 'No arena capability has been issued yet')
                    : t('game.content.koth.no_token', 'No capability was issued for this crown cycle')}
              </Text>
            )}
          </div>
        )}
        {isApiArena && tokenData?.status === 'ready' && (
          <Button
            className={classes.rotate}
            color="orange"
            variant="subtle"
            loading={rotating}
            leftSection={<Icon path={mdiRefresh} size={0.75} aria-hidden="true" />}
            onClick={confirmRotation}
          >
            {t('game.button.koth.rotate_capability', 'Rotate token')}
          </Button>
        )}
      </div>

      {/* No hill rendered yet — the operator has not ensured containers, or a
          lifecycle transition is rebuilding it. Surface a hint instead of silence. */}
      {!stateData?.ip && stateData && !isResetting && (
        <StatusAlert tone="warning" variant="light" p="xs">
          <Text size="sm">
            {t(
              'game.content.koth.no_hill',
              'Hill not running yet. If this persists, ask the operator to ensure containers.'
            )}
          </Text>
        </StatusAlert>
      )}

      <Text className={panel.label}>
        {isApiArena
          ? t(
              'game.content.koth.api_capability_lifetime',
              'Use only this token to enter the arena; RSCTF supplies your team identity automatically. It stays valid for the entire event unless you rotate it after exposure.'
            )
          : t(
              'game.content.koth.patch_lifetime',
              'Patching is encouraged, but every patch and foothold lasts only until the next crown-cycle reset.'
            )}
      </Text>
    </div>
  )
}
