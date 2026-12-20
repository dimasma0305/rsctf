import { Button, Group, Stack, Text, Tooltip } from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import { mdiConsole, mdiDownload, mdiRefresh, mdiRestart, mdiServerNetwork } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useCallback, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR, { type KeyedMutator, useSWRConfig } from 'swr'
import { SnapshotDownloadButton } from '@Components/SnapshotDownloadButton'
import { VpnAvailability } from '@Components/VpnAvailability'
import { invalidateServiceBuilds } from '@Components/competition/AdPatchBuildAction'
import { AdPatchPreviewPanel, type PatchDrafts, type PatchUnlockResult } from '@Components/competition/AdPatchPreviewPanel'
import { ByocSourceHistory } from '@Components/competition/ByocSourceHistory'
import { CompetitionPanelHeader } from '@Components/competition/CompetitionPanelHeader'
import { CompetitionValue } from '@Components/competition/CompetitionValue'
import { FlagDeliveryNotice } from '@Components/competition/FlagDeliveryNotice'
import { AdSshProof } from '@Components/competition/AdSshProof'
import { CooldownDescription, ServiceCooldown } from '@Components/competition/ServiceCooldown'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { serviceAddress } from '@Utils/AdServiceAddress'
import { sshCommand } from '@Utils/AdSshEndpoint'
import { downloadBlob } from '@Utils/ApiHelper'
import { assertJsonResponse, isChallengePollRetryable } from '@Utils/ChallengePolling'
import { createOperationId, recoverAdServiceJob, waitForControlJob } from '@Utils/ControlJobs'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { showErrorMsg } from '@Utils/Shared'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import { useConfig } from '@Hooks/useConfig'
import api, {
  AdScoreboardModel,
  AdServiceDeliveryState,
  AdSshKeyInfoModel,
  AdStateModel,
  AdTeamServiceStateModel,
} from '@Api'
import panel from '@Styles/CompetitionPanel.module.css'

interface AdChallengePanelProps {
  gameId: number
  challengeId: number
  active: boolean
  /** Authoritative challenge ownership from the player challenge DTO. This is
   * available before the first BYOC agent creates a team-service row. */
  selfHosted?: boolean
  /**
   * Render ONLY the post-game snapshot (service backup) download, hiding the
   * live defending/SSH/reset state. Used after the game ends in practice mode,
   * where the challenge is shown as a standard practice container but the team's
   * defended-service backup must still be downloadable.
   */
  snapshotOnly?: boolean
  stateOwner?: AdStateOwner
  onPatchUnlockResult?: (result: PatchUnlockResult) => void
  focusAfterPatchUnlock?: PatchUnlockResult['kind']
}

export interface AdStateOwner {
  patchDrafts?: PatchDrafts
  data?: AdStateModel
  error?: unknown
  mutate: KeyedMutator<AdStateModel>
}

interface ByocEnrollmentProps {
  gameId: number
  challengeId: number
  state: 'byoc-absent' | 'byoc-connecting' | 'byoc-healthy' | 'byoc-stale'
}

export const adServicePresentationState = (
  service: AdTeamServiceStateModel | undefined,
  selfHosted: boolean
): 'managed-absent' | 'managed' | ByocEnrollmentProps['state'] => {
  const isSelfHosted = selfHosted || service?.selfHosted === true
  if (!service) return isSelfHosted ? 'byoc-absent' : 'managed-absent'
  const endpointPublished = Boolean(serviceAddress(service))
  if (!isSelfHosted) return endpointPublished ? 'managed' : 'managed-absent'
  // Scoring can create the team-service row before the first agent connects.
  const awaitingCheck = endpointPublished ? 'byoc-connecting' : 'byoc-absent'
  switch (service.deliveryState) {
    case AdServiceDeliveryState.ByocHealthy:
      return 'byoc-healthy'
    case AdServiceDeliveryState.ByocStale:
      return 'byoc-stale'
    case AdServiceDeliveryState.ByocConnecting:
      return awaitingCheck
  }
  // Rolling upgrades can briefly pair a new client with an older cached state
  // response. Preserve safe BYOC guidance until the authoritative enum arrives.
  if (endpointPublished && service.lastCheckStatus === 'Ok') return 'byoc-healthy'
  if (service.lastCheckStatus) return 'byoc-stale'
  return awaitingCheck
}

const ByocEnrollment: FC<ByocEnrollmentProps> = ({ gameId, challengeId, state }) => {
  const { t } = useTranslation()
  const unavailable = useConfig().config.adVpnEnabled === false
  const [downloadBusy, setDownloadBusy] = useState(false)
  const setupFilename = `setup-${gameId}-${challengeId}.sh`
  const download = (kind: 'Setup' | 'Compose') => {
    const suffix = kind === 'Setup' ? 'setup' : 'compose'
    void downloadBlob(
      `byoc-${suffix}:${gameId}:${challengeId}`,
      () =>
        api.instance.get(`/api/Game/${gameId}/Ad/Byoc/${kind}/${challengeId}`, {
          responseType: 'blob',
        }),
      setDownloadBusy,
      t,
      kind === 'Setup' ? setupFilename : 'compose.yaml'
    )
  }
  const content = {
    'byoc-absent': {
      tone: 'info' as const,
      title: t('game.content.ad.byoc.setup_title', 'Set up your BYOC service'),
      description: t(
        'game.content.ad.byoc.waiting_description',
        'Download the setup script and run {{command}} on your team’s service host. Docker Compose starts the service and reporting agent in the background.',
        { command: `sh ${setupFilename}` }
      ),
    },
    'byoc-connecting': {
      tone: 'info' as const,
      title: t('game.content.ad.byoc.connecting_title', 'BYOC agent is connecting'),
      description: t(
        'game.content.ad.byoc.connecting_description',
        'Your team service is registered. You can close the setup terminal. Keep Docker running while RSCTF checks the connection.'
      ),
    },
    'byoc-healthy': {
      tone: 'success' as const,
      title: t('game.content.ad.byoc.healthy_title', 'BYOC service is online'),
      description: t(
        'game.content.ad.byoc.healthy_description',
        'The outbound BYOC agent is connected and the latest service check passed. Keep the service and agent running for the event.'
      ),
    },
    'byoc-stale': {
      tone: 'warning' as const,
      title: t('game.content.ad.byoc.stale_title', 'BYOC service needs attention'),
      description: t(
        'game.content.ad.byoc.stale_description',
        'The latest relay or service health check is no longer healthy. Restart the BYOC stack on your service host and inspect its logs; you do not need an operator to provision a container.'
      ),
    },
  }[state]
  return (
    <StatusAlert
      iconPath={mdiServerNetwork}
      tone={unavailable ? 'warning' : content.tone}
      variant="light"
      p="xs"
      title={unavailable ? 'BYOC' : content.title}
      role="status"
    >
      <Stack gap={6}>
        <VpnAvailability>
          <Text size="xs">{content.description}</Text>
          <Group gap="xs" wrap="wrap">
            <Button
              onClick={() => download('Setup')}
              disabled={downloadBusy}
              size="xs"
              variant="default"
              leftSection={<Icon path={mdiDownload} size={0.7} aria-hidden="true" />}
            >
              {t('game.button.ad.byoc.download', 'Download setup script')}
            </Button>
            <Tooltip
              label={t(
                'game.tooltip.ad.byoc.byo',
                'Save compose.yaml in a folder for this challenge. Run docker compose up -d in that folder to start your service and agent.'
              )}
            >
              <Button onClick={() => download('Compose')} disabled={downloadBusy} size="xs" variant="subtle">
                {t('game.button.ad.byoc.byo', 'Bring your own service')}
              </Button>
            </Tooltip>
          </Group>
        </VpnAvailability>
        <ByocSourceHistory gameId={gameId} challengeId={challengeId} />
      </Stack>
    </StatusAlert>
  )
}

/**
 * Per-challenge A&amp;D status block: container IP+port, the current flag the
 * team should defend, the latest health-check verdict, and a reset-to-baseline
 * button. The token-management UI and the API/curl docs live in the A&amp;D
 * Toolkit modal (sidebar button) so this panel only shows live per-team
 * operational state.
 */
export const AdChallengePanel: FC<AdChallengePanelProps> = ({
  gameId,
  challengeId,
  active,
  selfHosted = false,
  snapshotOnly,
  stateOwner,
  onPatchUnlockResult,
  focusAfterPatchUnlock,
}) => {
  const { t } = useTranslation()
  const { mutate } = useSWRConfig()
  const stateRequest = useCallback(
    async (signal: AbortSignal) => {
      const response = await api.game.gameAdState(gameId, { signal })
      return assertJsonResponse(response)
    },
    [gameId]
  )
  const polledState = useChallengePolling<AdStateModel>({
    key: gameId > 0 ? `/api/Game/${gameId}/Ad/State` : null,
    active: active && !stateOwner,
    refreshInterval: snapshotOnly ? 0 : 10_000,
    request: stateRequest,
  })
  const stateError = stateOwner?.error ?? polledState.error
  const adState = stateError && !isChallengePollRetryable(stateError) ? undefined : stateOwner?.data ?? polledState.data
  const mutateState = stateOwner?.mutate ?? polledState.mutate
  const service: AdTeamServiceStateModel | undefined = adState?.services.find((s) => s.challengeId === challengeId)
  const sshRequest = useCallback(
    async (signal: AbortSignal) => {
      const response = await api.game.adGameGetSshKey(gameId, { signal })
      return assertJsonResponse(response)
    },
    [gameId]
  )
  const { data: sshKey, error: sshError, mutate: refreshKey } = useChallengePolling<AdSshKeyInfoModel>({
    key: gameId > 0 ? `/api/Game/${gameId}/Ad/Ssh/Key` : null,
    active: active && !snapshotOnly && !selfHosted && !!service && !service.selfHosted && !service.zipPatchEnabled,
    refreshInterval: 30_000,
    request: sshRequest,
  })
  const [resetting, setResetting] = useState<'starter' | 'previous' | null>(null)
  const resetPromiseRef = useRef<Promise<void> | null>(null)
  const resetAbortRef = useRef<AbortController | null>(null)
  useEffect(() => () => resetAbortRef.current?.abort(), [])

  // The shared service poll sees replacements made in another tab or by a
  // teammate. Ready builds stop polling, so refresh them on that transition
  // and when the cooldown expires. Local resets already refresh on completion.
  const serviceId = service?.adTeamServiceId
  const replacedAt = service?.lastResetAt ?? null
  const cooling = !selfHosted && !service?.selfHosted && (service?.resetCooldownSecondsRemaining ?? 0) > 0
  const timerId = useId()
  const cooldownId = cooling ? timerId : undefined
  const canReset = service?.canReset === true && !cooling
  const previousService = useRef<{ id: number; replacedAt: number | null; canReset: boolean; cooling: boolean } | null>(null)
  useEffect(() => {
    const previous = previousService.current
    previousService.current = serviceId == null ? null : { id: serviceId, replacedAt, canReset, cooling }
    if (serviceId == null || previous?.id !== serviceId || resetting) return
    if (previous.replacedAt !== replacedAt || (!previous.canReset && canReset) || (previous.cooling && !cooling)) {
      void invalidateServiceBuilds(mutate, gameId, challengeId, serviceId).catch(() => {})
    }
  }, [serviceId, replacedAt, canReset, cooling, resetting, mutate, gameId, challengeId])

  // One bounded read of the shared board (deduped with the scoreboard page) so the
  // panel can show this service's current field-best scoring multiplier.
  const { data: adScoreboard } = useSWR<AdScoreboardModel>(
    active && gameId > 0 ? `/api/Game/${gameId}/Ad/Scoreboard` : null,
    () => api.game.gameAdScoreboard(gameId).then((response) => response.data),
    { revalidateOnFocus: false, dedupingInterval: 60_000 }
  )
  const serviceNormalization = adScoreboard?.challenges?.find((c) => c.challengeId === challengeId)
  const isSelfHosted = selfHosted || service?.selfHosted === true
  const address = serviceAddress(service)
  const patchKey = active && !snapshotOnly && !isSelfHosted && service
    ? `${stateOwner?.patchDrafts?.scope ?? gameId}:${challengeId}:${service.adTeamServiceId}`
    : null
  // Wait for the first complete endpoint. A replacement can temporarily
  // withdraw it without changing the service that owns the selected ZIP.
  const [lastEndpoint, setLastEndpoint] = useState<{ key: string; address: string } | null>(null)
  useEffect(() => {
    if (!patchKey) setLastEndpoint(null)
    else if (address) setLastEndpoint({ key: patchKey, address })
    else {
      const timeout = window.setTimeout(() => setLastEndpoint(null), 60_000)
      return () => window.clearTimeout(timeout)
    }
  }, [address, patchKey])
  const previousAddress = lastEndpoint?.key === patchKey ? lastEndpoint.address : undefined

  // ZIP-only services cannot create SSH reports. Preserve access to real
  // historical reports after an organizer changes the editing mode.
  const sshHistory = useCallback(async (signal: AbortSignal) => {
    const history = assertJsonResponse(await api.game.sshSourceHistory(gameId, challengeId, undefined, { signal }))
    const events = history?.events ?? []
    return {
      exists: events.length > 0,
      comparable: events.some(event => event.status === 'observed' && (event.trackedFiles ?? 0) > 0),
    }
  }, [gameId, challengeId])
  const { data: reports } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/ssh-source:availability:${serviceId}`,
    active: !!patchKey && !!service?.zipPatchEnabled && !!(address || previousAddress) && !stateError,
    refreshInterval: 0,
    revalidateOnFocus: false,
    request: sshHistory,
  })

  // The team's post-game service backup (the defended container, as a loadable
  // Docker image). Stays available after the game ends so players can keep it.
  const snapshotDownload =
    service && service.snapshotAvailable ? (
      <Group gap={6} align="center" wrap="nowrap">
        <Text size="xs" c="dimmed">
          {t('game.content.ad.snapshot', 'Post-game snapshot')}:
        </Text>
        <Tooltip label={t('game.tooltip.ad.snapshot', 'Download the final container filesystem as a TAR archive.')}>
          <SnapshotDownloadButton
            url={api.game.gameAdDownloadSnapshotUrl(gameId, service.adTeamServiceId)}
            filename={`ad-snapshot-service${service.adTeamServiceId}.tar.gz`}
            downloadKey={`player:snapshot:${gameId}:${service.adTeamServiceId}`}
            label={t('game.button.ad.download_snapshot', 'Download .tar.gz')}
            size="compact-xs"
            variant="light"
          />
        </Tooltip>
      </Group>
    ) : null

  const stateFailure = stateError ? (
    <StatusAlert tone={adState ? 'warning' : 'error'} variant="light">
      <Stack gap="xs">
        <Text size="sm">
          {adState
            ? t(
                'game.content.ad.state_refresh_error',
                'The A&D service information could not be refreshed. Showing the last available data.'
              )
            : httpErrorStatus(stateError) === 401
              ? t(
                  'game.content.ad.state_session_expired',
                  'Your session expired. Sign in again to load the A&D service.'
                )
              : httpErrorStatus(stateError) === 403
                ? t(
                    'game.content.ad.state_access_revoked',
                    'Your A&D access was revoked or is no longer valid. Rejoin the event or ask an organizer to check your participation.'
                  )
                : t('game.content.ad.state_load_error', 'The A&D service information could not be loaded.')}
        </Text>
        <Group>
          <Button
            size="xs"
            variant="default"
            leftSection={<Icon path={mdiRefresh} size={0.7} aria-hidden="true" />}
            aria-label={t('game.button.ad.retry_state', 'Retry A&D state')}
            onClick={() => void mutateState()}
          >
            {t('common.button.retry', 'Retry')}
          </Button>
        </Group>
      </Stack>
    </StatusAlert>
  ) : null

  // Post-end practice: the challenge is shown as a standard container, but the
  // team's service backup must still be reachable — render just that.
  if (snapshotOnly) {
    if (!stateFailure) return snapshotDownload
    return (
      <Stack gap="xs">
        {stateFailure}
        {snapshotDownload}
      </Stack>
    )
  }

  const renderSshHint = () => {
    if (sshError || !sshKey) return sshError ? (
      <StatusAlert tone="warning">
        {t('game.ad.ssh.failed', 'Could not load SSH access.')}
        <Button variant="subtle" onClick={() => void refreshKey().catch(() => undefined)}>{t('common.retry', 'Retry')}</Button>
      </StatusAlert>
    ) : <Text size="sm" role="status">{t('game.ad.ssh.loading', 'Checking SSH access…')}</Text>
    const cmd = sshCommand(challengeId, sshKey.jumpHost)
    if (!cmd) return <StatusAlert tone="warning">
      {t('game.ad.ssh.unconfigured', 'The SSH address is unavailable. Ask the organizer to check the SSH endpoint.')}
    </StatusAlert>
    return (
      <Stack gap="xs">
      <CompetitionValue
        value={cmd}
        copyLabel={t('game.tooltip.copy.ssh_cmd', 'Copy ssh command')}
        muted={!sshKey.exists}
        label={
          <Tooltip
            label={
              sshKey.exists
                ? t('game.tooltip.ad.ssh_key_registered', 'Your SSH key is registered')
                : t('game.tooltip.ad.ssh_not_ready', 'Register an SSH key in the Toolkit first')
            }
          >
            <span className={panel.row}>
              <Icon path={mdiConsole} size={0.7} aria-hidden="true" />
              SSH
            </span>
          </Tooltip>
        }
      />
      <Text size="sm">{sshKey.exists
        ? t('game.ad.ssh.use', 'Use the private key that matches your team’s registered SSH key.')
        : t('game.tooltip.ad.ssh_not_ready', 'Register an SSH key in the Toolkit first')}</Text>
      </Stack>
    )
  }

  const onReset = async (target: 'starter' | 'previous') => {
    if (!service) return
    if (resetPromiseRef.current) return resetPromiseRef.current
    const operationId = createOperationId()
    const controller = new AbortController()
    resetAbortRef.current?.abort()
    resetAbortRef.current = controller
    setResetting(target)
    const request = (async () => {
      try {
        let job
        try {
          const submit = target === 'previous' ? api.game.gameAdRollbackService : api.game.gameAdResetService
          job = (
            await submit(gameId, service.adTeamServiceId, operationId, {
              signal: controller.signal,
            })
          ).data
        } catch (error) {
          job = await recoverAdServiceJob(
            error,
            gameId,
            service.adTeamServiceId,
            operationId,
            target === 'previous' ? 'AdRollback' : 'AdReset',
            controller.signal
          )
        }
        const completed = await waitForControlJob(
          job,
          controller.signal,
          async (jobId, signal) => (await api.game.gameAdResetJob(gameId, jobId, { signal })).data
        )
        showNotification({
          color: 'teal',
          icon: <Icon path={mdiRestart} size={1} />,
          title:
            target === 'previous'
              ? t('game.notification.ad.rollback_finished', 'Rollback finished')
              : t('game.notification.ad.reset_finished.title', 'Reset finished'),
          message:
            completed.result?.reset === false
              ? t(
                  'game.notification.ad.reset_finished.already_replaced',
                  'Another operation already replaced your service.'
                )
              : t('game.notification.ad.reset_finished.message', 'Your service has been rebuilt.'),
        })
        await Promise.all([mutateState(), invalidateServiceBuilds(mutate, gameId, challengeId, service.adTeamServiceId)])
      } catch (e) {
        if (!(e instanceof DOMException && e.name === 'AbortError')) showErrorMsg(e, t)
      }
    })()
    resetPromiseRef.current = request
    try {
      await request
    } finally {
      if (resetPromiseRef.current === request) resetPromiseRef.current = null
      if (resetAbortRef.current === controller) resetAbortRef.current = null
      setResetting(null)
    }
  }

  if (!adState) {
    if (stateFailure) {
      if (!isSelfHosted) return stateFailure
      return (
        <Stack gap="xs">
          {stateFailure}
          <ByocEnrollment gameId={gameId} challengeId={challengeId} state="byoc-absent" />
        </Stack>
      )
    }
    return <LoadingState />
  }

  const patchTools = service && patchKey && (address || previousAddress) ? (
    <div key={patchKey} className={panel.patchTools} hidden={!address || Boolean(stateFailure)}>
      <CooldownDescription.Provider value={cooldownId}>
        <AdPatchPreviewPanel
          currentRound={adState.currentRound}
          gameId={gameId}
          challengeId={challengeId}
          serviceId={service.adTeamServiceId}
          drafts={stateOwner?.patchDrafts}
          compareSsh={reports?.comparable === true}
          onUnlockResult={onPatchUnlockResult}
          focusAfterUnlock={focusAfterPatchUnlock}
        />
      </CooldownDescription.Provider>
      {(!service.zipPatchEnabled || reports?.exists) && (
        <div className={panel.row}>
          <ByocSourceHistory hostedSsh gameId={gameId} challengeId={challengeId} />
        </div>
      )}
    </div>
  ) : null

  if (!isSelfHosted && !address) {
    const unavailable = service?.lastCheckStatus === 'Offline' ? (
      <StatusAlert tone="warning" title={t('game.content.ad.no_service.offline', 'Your service is offline')}>
        {t(
          'game.content.ad.no_service.report',
          'The last check failed and no address is available. Select “Report challenge” to notify the organizers.'
        )}
      </StatusAlert>
    ) : previousAddress ? (
      <StatusAlert tone="info" role="status" title={t('game.content.ad.no_service.updating', 'Updating your service')}>
        {t('game.content.ad.no_service.previous', 'Last known address: {{address}}. Wait for the live address before reconnecting.', {
          address: previousAddress,
        })}
      </StatusAlert>
    ) : (
      <StatusAlert tone="info" title={t('game.content.ad.no_service.title', 'Waiting for your team’s service')}>
        {t(
          'game.content.ad.no_service.description',
          'Your IP and port will appear here automatically. If they’re still missing after a few minutes, select “Report challenge”.'
        )}
      </StatusAlert>
    )
    return (
      <div className={panel.root}>
        {stateFailure ?? unavailable}
        {patchTools}
        {snapshotDownload}
      </div>
    )
  }
  if (!service) {
    return (
      <Stack gap="xs">
        {stateFailure}
        <ByocEnrollment gameId={gameId} challengeId={challengeId} state="byoc-absent" />
      </Stack>
    )
  }

  return (
    <div className={panel.root}>
      {stateFailure}
      <section className={panel.section}>
        <CompetitionPanelHeader
          title={t('game.content.ad.defend_target', 'Your service')}
          icon={mdiServerNetwork}
          status={service.lastCheckStatus}
          score={serviceNormalization && {
            label: t('game.content.ad.multiplier_badge', {
              defaultValue: 'Score ×{{multiplier}}',
              multiplier: (serviceNormalization.settledMultiplier ?? 1).toFixed(2),
            }),
            help: t('game.content.ad.multiplier_tooltip', {
              defaultValue:
                'Scoring multiplier: the field’s best local score on this challenge is {{best}}, so every team’s local score is scaled ×{{multiplier}} (cap ×{{cap}}) before the {{weight}} challenge weight applies. It changes as the field improves.',
              best: (serviceNormalization.settledFieldBest ?? 0).toFixed(1),
              multiplier: (serviceNormalization.settledMultiplier ?? 1).toFixed(2),
              cap: adScoreboard?.maxFieldBestMultiplier ?? 4,
              weight: (serviceNormalization.serviceWeight ?? 1).toFixed(2),
            }),
          }}
        >
          {!isSelfHosted && (
            <div className={panel.row}>
              {service.previousImageAvailable && (
                <Button
                  size="xs"
                  variant="default"
                  loading={resetting === 'previous'}
                  aria-describedby={cooldownId}
                  disabled={Boolean(stateFailure) || !canReset || resetting !== null}
                  onClick={() => void onReset('previous')}
                >
                  {t('game.button.ad.rollback_previous', 'Restore previous image')}
                </Button>
              )}
              <Tooltip
                label={
                  t('game.tooltip.ad.reset', 'Rebuild this container to baseline (you lose SLA during the rebuild)')
                }
                disabled={cooling}
              >
                <Button
                  size="xs"
                  variant="default"
                  aria-label={t('game.button.ad.reset', 'Reset')}
                  leftSection={<Icon path={mdiRestart} size={0.75} aria-hidden="true" />}
                  loading={resetting === 'starter'}
                  aria-describedby={cooldownId}
                  disabled={Boolean(stateFailure) || !canReset || resetting !== null}
                  onClick={() => void onReset('starter')}
                >
                  {t('game.button.ad.reset', 'Reset')}
                </Button>
              </Tooltip>
            </div>
          )}
        </CompetitionPanelHeader>
        {cooldownId && (
          <ServiceCooldown id={cooldownId} resetAt={replacedAt} remaining={service.resetCooldownSecondsRemaining ?? 0} />
        )}

        {isSelfHosted && (
          <ByocEnrollment
            gameId={gameId}
            challengeId={challengeId}
            state={adServicePresentationState(service, true) as ByocEnrollmentProps['state']}
          />
        )}
        {address && (
          <CompetitionValue
            label={t('game.content.ad.service_address', 'IP and port')}
            value={address}
            copyLabel={t('game.tooltip.copy.ip_port', 'Copy IP:port')}
          />
        )}
        {!adState.flagsReady && adState.currentRound > 0 && (
          <LoadingState
            variant="inline"
            showLabel
            color="yellow"
            label={t(
              'game.content.ad.flags_syncing.description',
              'This round’s flags are still syncing. Wait before attacking or updating your defended flag.'
            )}
          />
        )}
        {adState.flagsReady && adState.flagDeliveryFailures > 0 && (
          <StatusAlert tone="warning" role="status">
            <FlagDeliveryNotice count={adState.flagDeliveryFailures} round={adState.currentRound} />
          </StatusAlert>
        )}
        {adState.flagsReady && service.currentFlag && (
          <CompetitionValue
            sensitive
            label={t('game.content.ad.flag_to_defend', 'Defending')}
            value={service.currentFlag}
            copyLabel={t('game.tooltip.copy.flag', 'Copy flag')}
          />
        )}

        {!isSelfHosted && !service.zipPatchEnabled && renderSshHint()}
        {active && !snapshotOnly && !isSelfHosted && !service.zipPatchEnabled && service.sshRequiresFlag && (
          <AdSshProof
            key={`${gameId}:${challengeId}:${service.adTeamServiceId}`}
            gameId={gameId}
            service={service}
            state={adState}
            hasKey={sshKey?.exists}
            available={!sshError && !!sshKey && !!sshCommand(challengeId, sshKey.jumpHost)}
            refresh={() => Promise.all([mutateState(), refreshKey()])}
          />
        )}
        {!isSelfHosted && service.zipPatchEnabled && (
          <div className={`${panel.divider} ${panel.label}`}>
            {t('game.ad.patch.ssh_disabled', 'SSH is disabled for this challenge. Use ZIP patches to edit your service.')}
          </div>
        )}
      </section>

      {patchTools}
      {snapshotDownload}
    </div>
  )
}
