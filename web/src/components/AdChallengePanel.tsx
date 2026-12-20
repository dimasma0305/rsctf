import { Button, Group, Stack, Text, Tooltip } from '@mantine/core'
import { mdiConsole, mdiDownload, mdiRefresh, mdiRestart, mdiServerNetwork } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useCallback, useEffect, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR, { type KeyedMutator } from 'swr'
import { SnapshotDownloadButton } from '@Components/SnapshotDownloadButton'
import { VpnAvailability } from '@Components/VpnAvailability'
import { AdPatchPreviewPanel, type PatchDrafts, type PatchUnlockResult } from '@Components/competition/AdPatchPreviewPanel'
import { ByocSourceHistory } from '@Components/competition/ByocSourceHistory'
import { CompetitionPanelHeader } from '@Components/competition/CompetitionPanelHeader'
import { CompetitionValue } from '@Components/competition/CompetitionValue'
import { FlagDeliveryNotice } from '@Components/competition/FlagDeliveryNotice'
import { AdSshProof } from '@Components/competition/AdSshProof'
import { ServiceCooldown } from '@Components/competition/ServiceCooldown'
import { DeploymentContext, useServiceReplacement } from '@Components/competition/ServiceReplacement'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { serviceAddress } from '@Utils/AdServiceAddress'
import { sshCommand } from '@Utils/AdSshEndpoint'
import { downloadBlob } from '@Utils/ApiHelper'
import { assertJsonResponse, isChallengePollRetryable } from '@Utils/ChallengePolling'
import { httpErrorStatus } from '@Utils/ProfileRetry'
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
  const serviceId = service?.adTeamServiceId
  const isSelfHosted = selfHosted || service?.selfHosted === true
  const endpointKey = active && !snapshotOnly && service
    ? `${stateOwner?.patchDrafts?.scope ?? gameId}:${challengeId}:${service.adTeamServiceId}`
    : null
  const patchKey = isSelfHosted ? null : endpointKey
  const cooling = !isSelfHosted && (service?.resetCooldownSecondsRemaining ?? 0) > 0
  const deployAt = service?.deployAvailableAt ?? null
  const timerId = useId()
  const deployTimerId = useId()
  const pendingId = useId()
  const cooldownId = cooling ? timerId : undefined
  // Older servers expose only the shared cooldown during a rolling upgrade.
  const legacy = service?.deployAvailableAt === undefined
  const deployCooldown = deployAt !== null ? deployTimerId : legacy ? cooldownId : undefined
  const { replacing, replace } = useServiceReplacement({
    gameId,
    challengeId,
    serviceId,
    scope: patchKey,
    replacedAt: service?.lastReplacedAt ?? service?.lastResetAt ?? null,
    blocked: !!service?.replacementPending || !!deployCooldown,
    refresh: mutateState,
  })
  const pending = service?.replacementPending === true || replacing !== null
  const canReset = service?.canReset === true && !cooling && !pending

  // One bounded read of the shared board (deduped with the scoreboard page) so the
  // panel can show this service's current field-best scoring multiplier.
  const { data: adScoreboard } = useSWR<AdScoreboardModel>(
    active && gameId > 0 ? `/api/Game/${gameId}/Ad/Scoreboard` : null,
    () => api.game.gameAdScoreboard(gameId).then((response) => response.data),
    { revalidateOnFocus: false, dedupingInterval: 60_000 }
  )
  const serviceNormalization = adScoreboard?.challenges?.find((c) => c.challengeId === challengeId)
  const address = serviceAddress(service)
  const snapshot = adState?.snapshotAt == null ? null : dayjs(adState.snapshotAt)
  // Wait for the first complete endpoint. A replacement can temporarily
  // withdraw it without changing the service that owns the selected ZIP.
  const [lastEndpoint, setLastEndpoint] = useState<{ key: string; address: string; changed: boolean } | null>(null)
  useEffect(() => {
    if (!endpointKey) setLastEndpoint(null)
    else if (address) {
      setLastEndpoint(previous => ({
        key: endpointKey,
        address,
        changed: previous?.key === endpointKey && previous.address !== address,
      }))
    } else {
      const timeout = window.setTimeout(() => setLastEndpoint(null), 60_000)
      return () => window.clearTimeout(timeout)
    }
  }, [address, endpointKey])
  const previousAddress = lastEndpoint?.key === endpointKey ? lastEndpoint.address : undefined
  const addressChanged = !!address && previousAddress === address && lastEndpoint?.changed
  useEffect(() => {
    if (!addressChanged) return
    const timeout = window.setTimeout(() => {
      setLastEndpoint(previous => previous?.key === endpointKey && previous.address === address
        ? { ...previous, changed: false }
        : previous)
    }, 60_000)
    return () => window.clearTimeout(timeout)
  }, [addressChanged, address, endpointKey])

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
                'The A&D service information could not be refreshed. Retry to confirm the current address and access.'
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
            onClick={() => void mutateState().catch(() => undefined)}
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
              {t('game.ad.ssh.gateway', 'SSH gateway')}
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
      <DeploymentContext.Provider value={{
        blockedBy: pending ? pendingId : deployCooldown,
        activatingRevision: replacing?.kind === 'AdActivate' ? replacing.revision : undefined,
        deploy: (revision, attempt) => replace({ kind: 'AdActivate', revision, attempt }),
      }}>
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
      </DeploymentContext.Provider>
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
                  loading={replacing?.kind === 'AdRollback'}
                  aria-describedby={pending ? pendingId : legacy ? cooldownId : undefined}
                  disabled={Boolean(stateFailure) || pending || (legacy && !canReset)}
                  onClick={() => void replace({ kind: 'AdRollback' })}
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
                  loading={replacing?.kind === 'AdReset'}
                  aria-describedby={pending ? pendingId : cooldownId}
                  disabled={Boolean(stateFailure) || !canReset}
                  onClick={() => void replace({ kind: 'AdReset' })}
                >
                  {t('game.button.ad.reset', 'Reset')}
                </Button>
              </Tooltip>
            </div>
          )}
        </CompetitionPanelHeader>
        {pending && <Text size="sm" role="status" id={pendingId}>
          {t('game.ad.patch.replacing', 'A service change is in progress.')}
        </Text>}
        {deployAt !== null && <ServiceCooldown id={deployTimerId} deployAt={deployAt} />}
        {cooldownId && (
          <ServiceCooldown id={cooldownId} resetAt={service.lastResetAt ?? null} remaining={service.resetCooldownSecondsRemaining ?? 0} />
        )}

        {isSelfHosted && (
          <ByocEnrollment
            gameId={gameId}
            challengeId={challengeId}
            state={adServicePresentationState(service, true) as ByocEnrollmentProps['state']}
          />
        )}
        {address && !stateFailure && addressChanged && (
          <StatusAlert tone="info" role="status">
            {t('game.content.ad.service_address_changed', 'Your service address changed. Copy the new address before reconnecting.')}
          </StatusAlert>
        )}
        {address && !stateFailure && (
          <CompetitionValue
            key={address}
            label={t('game.content.ad.service_address', 'IP and port')}
            value={address}
            copyLabel={t('game.tooltip.copy.ip_port', 'Copy IP:port')}
          />
        )}
        {address && snapshot?.isValid() && (
          <Text size="xs" c="dimmed">
            {t('game.content.ad.service_updated', 'Last updated {{time}}', { time: snapshot.format('HH:mm:ss') })}
          </Text>
        )}
        {!stateFailure && !adState.flagsReady && adState.currentRound > 0 && (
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
        {!stateFailure && adState.flagsReady && adState.flagDeliveryFailures > 0 && (
          <StatusAlert tone="warning" role="status">
            <FlagDeliveryNotice count={adState.flagDeliveryFailures} round={adState.currentRound} />
          </StatusAlert>
        )}
        {!stateFailure && adState.flagsReady && !service.allowOwnFlagForSshUnlock && service.currentFlag && (
          <CompetitionValue
            sensitive
            label={t('game.content.ad.flag_to_defend', 'Defending')}
            value={service.currentFlag}
            copyLabel={t('game.tooltip.copy.flag', 'Copy flag')}
          />
        )}

        {!stateFailure && !isSelfHosted && !service.zipPatchEnabled && renderSshHint()}
        {active && !snapshotOnly && !isSelfHosted && !service.zipPatchEnabled && (
          <AdSshProof
            key={`${endpointKey}:${service.sshRequiresFlag === true}:${service.allowOwnFlagForSshUnlock === true}`}
            gameId={gameId}
            service={service}
            state={adState}
            stale={Boolean(stateFailure)}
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
