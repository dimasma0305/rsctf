import { Badge, Button, CopyButton, Group, Stack, Text, Tooltip } from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import { mdiConsole, mdiDownload, mdiRefresh, mdiRestart, mdiServerNetwork } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR, { type KeyedMutator } from 'swr'
import { SnapshotDownloadButton } from '@Components/SnapshotDownloadButton'
import { VpnAvailability } from '@Components/VpnAvailability'
import { AdPatchPreviewPanel, type PatchUnlockResult } from '@Components/competition/AdPatchPreviewPanel'
import { ByocSourceHistory } from '@Components/competition/ByocSourceHistory'
import { FlagDeliveryNotice } from '@Components/competition/FlagDeliveryNotice'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { downloadBlob } from '@Utils/ApiHelper'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import { createOperationId, waitForControlJob } from '@Utils/ControlJobs'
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
import misc from '@Styles/Misc.module.css'

const statusColor = (s?: string | null) => {
  switch (s) {
    case 'Ok':
      return 'teal'
    case 'Mumble':
      return 'yellow'
    case 'Offline':
      return 'red'
    case 'InternalError':
      return 'gray'
    default:
      return 'gray'
  }
}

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
  if (!isSelfHosted) return 'managed'
  const endpointPublished = Boolean(service.containerIp && service.containerPort && service.containerPort > 0)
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
              <Button
                onClick={() => download('Compose')}
                disabled={downloadBusy}
                size="xs"
                variant="subtle"
                color="gray"
              >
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
  const adState = stateOwner?.data ?? polledState.data
  const stateError = stateOwner?.error ?? polledState.error
  const mutateState = stateOwner?.mutate ?? polledState.mutate
  const sshRequest = useCallback(
    async (signal: AbortSignal) => {
      const response = await api.game.adGameGetSshKey(gameId, { signal })
      return assertJsonResponse(response)
    },
    [gameId]
  )
  const { data: sshKey } = useChallengePolling<AdSshKeyInfoModel>({
    key: gameId > 0 ? `/api/Game/${gameId}/Ad/Ssh/Key` : null,
    active: active && !snapshotOnly,
    refreshInterval: 0,
    request: sshRequest,
  })
  const [resetting, setResetting] = useState<'starter' | 'previous' | null>(null)
  const resetPromiseRef = useRef<Promise<void> | null>(null)
  const resetAbortRef = useRef<AbortController | null>(null)
  useEffect(() => () => resetAbortRef.current?.abort(), [])

  const service: AdTeamServiceStateModel | undefined = adState?.services.find((s) => s.challengeId === challengeId)
  // One bounded read of the shared board (deduped with the scoreboard page) so the
  // panel can show this service's current field-best scoring multiplier.
  const { data: adScoreboard } = useSWR<AdScoreboardModel>(
    active && gameId > 0 ? `/api/Game/${gameId}/Ad/Scoreboard` : null,
    () => api.game.gameAdScoreboard(gameId).then((response) => response.data),
    { revalidateOnFocus: false, dedupingInterval: 60_000 }
  )
  const serviceNormalization = adScoreboard?.challenges?.find((c) => c.challengeId === challengeId)
  const isSelfHosted = selfHosted || service?.selfHosted === true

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

  // Render the `ssh <id>@host -p <port>` snippet the player runs to shell
  // into their container for THIS challenge. Host/port come from the SSH
  // key info endpoint (operator-configured Ad:Ssh:PublicHost/Port). We
  // only show the snippet once they've registered a key — otherwise it
  // would just confuse a player whose first auth would fail anyway.
  const renderSshHint = () => {
    if (!sshKey?.jumpHost) return null
    const [host, port] = sshKey.jumpHost.split(':')
    const cmd = `ssh ${challengeId}@${host} -p ${port ?? '22022'}`
    return (
      <Group gap={6} align="center" wrap="nowrap">
        <Tooltip
          label={
            sshKey.exists
              ? t('game.tooltip.ad.ssh_key_registered', 'Your SSH key is registered')
              : t('game.tooltip.ad.ssh_not_ready', 'Register an SSH key in the Toolkit first')
          }
        >
          <Group gap={4} wrap="nowrap" style={{ opacity: sshKey.exists ? 1 : 0.5 }}>
            <Icon path={mdiConsole} size={0.6} />
            <Text size="xs" c="dimmed">
              SSH:
            </Text>
          </Group>
        </Tooltip>
        <CopyButton value={cmd}>
          {({ copied, copy }) => (
            <Tooltip
              label={
                copied ? t('game.tooltip.copy.copied', 'Copied') : t('game.tooltip.copy.ssh_cmd', 'Copy ssh command')
              }
            >
              <Text
                className={misc.ffmono}
                size="xs"
                c={sshKey.exists ? undefined : 'dimmed'}
                truncate
                role="button"
                tabIndex={0}
                aria-label={t('game.tooltip.copy.ssh_cmd', 'Copy ssh command')}
                style={{ cursor: 'pointer' }}
                onClick={copy}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault()
                    copy()
                  }
                }}
              >
                {cmd}
              </Text>
            </Tooltip>
          )}
        </CopyButton>
      </Group>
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
          if (controller.signal.aborted) throw error
          // A 4xx response to a rollback is authoritative (e.g. another reset is active).
          const status = httpErrorStatus(error)
          if (target === 'previous' && status && status >= 400 && status < 500) throw error
          job = (await api.game.gameAdResetJobByOperation(gameId, operationId, { signal: controller.signal })).data
          if (target === 'previous' && job.kind !== 'AdRollback') throw error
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
        await mutateState()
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

  if (!service) {
    const missingService = isSelfHosted ? (
      <ByocEnrollment gameId={gameId} challengeId={challengeId} state="byoc-absent" />
    ) : (
      <StatusAlert tone="warning" title={t('game.content.ad.no_service.title', 'No service for your team yet')}>
        {t(
          'game.content.ad.no_service.description',
          'If you expected a container here, it hasn\'t been provisioned yet. Ask the operator to run "Ensure containers" from the A&D Ops console.'
        )}
      </StatusAlert>
    )
    if (!stateFailure) return missingService
    return (
      <Stack gap="xs">
        {stateFailure}
        {missingService}
      </Stack>
    )
  }

  return (
    <Stack gap={4}>
      {stateFailure}
      <Group justify="space-between" gap="xs" wrap="wrap" align="center">
        <Group gap="xs" wrap="wrap">
          <Text fw="bold" size="sm">
            {t('game.content.ad.defend_target', 'Your service')}
          </Text>
          <Badge
            size="sm"
            color={statusColor(service.lastCheckStatus)}
            variant={service.lastCheckStatus ? 'filled' : 'light'}
            style={{ flexShrink: 0 }}
          >
            {service.lastCheckStatus === 'InternalError'
              ? t('game.content.ad.checker_error', 'Checker error')
              : service.lastCheckStatus ?? t('game.content.ad.no_checks_yet', 'no checks yet')}
          </Badge>
          {serviceNormalization && (
            <Tooltip
              withinPortal
              multiline
              maw={320}
              label={t('game.content.ad.multiplier_tooltip', {
                defaultValue:
                  'Scoring multiplier: the field’s best local score on this challenge is {{best}}, so every team’s local score is scaled ×{{multiplier}} (cap ×{{cap}}) before the {{weight}} challenge weight applies. It changes as the field improves.',
                best: (serviceNormalization.settledFieldBest ?? 0).toFixed(1),
                multiplier: (serviceNormalization.settledMultiplier ?? 1).toFixed(2),
                cap: adScoreboard?.maxFieldBestMultiplier ?? 4,
                weight: (serviceNormalization.serviceWeight ?? 1).toFixed(2),
              })}
            >
              <Badge
                size="sm"
                color="grape"
                variant={(serviceNormalization.settledMultiplier ?? 1) > 1.005 ? 'filled' : 'light'}
                style={{ fontFamily: 'var(--mantine-font-family-monospace)', flexShrink: 0 }}
              >
                {t('game.content.ad.multiplier_badge', {
                  defaultValue: 'Score ×{{multiplier}}',
                  multiplier: (serviceNormalization.settledMultiplier ?? 1).toFixed(2),
                })}
              </Badge>
            </Tooltip>
          )}
        </Group>
        {!isSelfHosted && service.previousImageAvailable && (
          <Button
            size="xs"
            variant="default"
            style={{ flexShrink: 0 }}
            loading={resetting === 'previous'}
            disabled={!service.canReset || resetting !== null}
            onClick={() => void onReset('previous')}
          >
            {t('game.button.ad.rollback_previous', 'Restore previous image')}
          </Button>
        )}
        {/* Reset rebuilds an RSCTF-hosted container. For self-hosted (BYOC) the
            real container lives on the team's machine — they reset it there — so
            the relay reset would only confuse; hide it. */}
        {!isSelfHosted && (
          <Tooltip
            label={
              !service.canReset && service.resetCooldownSecondsRemaining
                ? t('game.tooltip.ad.reset_cooldown', {
                    seconds: service.resetCooldownSecondsRemaining,
                    defaultValue: 'On cooldown — {{seconds}}s remaining',
                  })
                : t('game.tooltip.ad.reset', 'Rebuild this container to baseline (you lose SLA during the rebuild)')
            }
          >
            <Button
              size="xs"
              variant="default"
              style={{ flexShrink: 0 }}
              aria-label={t('game.button.ad.reset', 'Reset')}
              leftSection={<Icon path={mdiRestart} size={0.7} />}
              loading={resetting === 'starter'}
              disabled={!service.canReset || resetting !== null}
              onClick={() => void onReset('starter')}
            >
              {!service.canReset && service.resetCooldownSecondsRemaining
                ? `${service.resetCooldownSecondsRemaining}s`
                : t('game.button.ad.reset', 'Reset')}
            </Button>
          </Tooltip>
        )}
      </Group>

      {isSelfHosted && (
        <ByocEnrollment
          gameId={gameId}
          challengeId={challengeId}
          state={adServicePresentationState(service, true) as ByocEnrollmentProps['state']}
        />
      )}

      {service.containerIp && (
        <Group gap={6} align="center" wrap="nowrap">
          <Text size="xs" c="dimmed">
            {t('game.content.ad.target', 'Target')}:
          </Text>
          <CopyButton value={`${service.containerIp}:${service.containerPort ?? ''}`}>
            {({ copied, copy }) => (
              <Tooltip
                label={
                  copied ? t('game.tooltip.copy.copied', 'Copied') : t('game.tooltip.copy.ip_port', 'Copy IP:port')
                }
              >
                <Text
                  className={misc.ffmono}
                  size="sm"
                  role="button"
                  tabIndex={0}
                  aria-label={t('game.tooltip.copy.ip_port', 'Copy IP:port')}
                  style={{ cursor: 'pointer' }}
                  onClick={copy}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault()
                      copy()
                    }
                  }}
                >
                  {service.containerIp}:{service.containerPort}
                </Text>
              </Tooltip>
            )}
          </CopyButton>
        </Group>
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
        <Group gap={6} align="flex-start" wrap="nowrap">
          <Text size="xs" c="dimmed">
            {t('game.content.ad.flag_to_defend', 'Defending')}:
          </Text>
          <CopyButton value={service.currentFlag}>
            {({ copied, copy }) => (
              <Tooltip
                label={copied ? t('game.tooltip.copy.copied', 'Copied') : t('game.tooltip.copy.flag', 'Copy flag')}
              >
                <Text
                  className={misc.ffmono}
                  size="xs"
                  c="dimmed"
                  truncate
                  role="button"
                  tabIndex={0}
                  aria-label={t('game.tooltip.copy.flag', 'Copy flag')}
                  style={{ cursor: 'pointer' }}
                  onClick={copy}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault()
                      copy()
                    }
                  }}
                >
                  {service.currentFlag}
                </Text>
              </Tooltip>
            )}
          </CopyButton>
        </Group>
      )}

      {/* SSH-jump reaches the RSCTF-hosted container; for self-hosted (BYOC) there
          is none (the team's service is on their own machine), so hide the hint. */}
      {!isSelfHosted &&
        (service.zipPatchEnabled ? (
          <Text size="xs" c="dimmed">
            {t(
              'game.ad.patch.ssh_disabled',
              'SSH is disabled for this challenge. Use ZIP patches to edit your service.'
            )}
          </Text>
        ) : (
          renderSshHint()
        ))}
      {active && !service.zipPatchEnabled && service.sshRequiresFlag && (
        <Text size="sm">{t('game.ad.patch.ssh_proof', 'Toolkit SSH requires a registered team key and an accepted flag submission for this challenge. Access expires when the flag expires.')}</Text>
      )}
      {active && !isSelfHosted && !stateFailure && (
        <ByocSourceHistory hostedSsh gameId={gameId} challengeId={challengeId} />
      )}

      {active && !isSelfHosted && !stateFailure && (
        <AdPatchPreviewPanel key={`${gameId}:${service.adTeamServiceId}`} gameId={gameId} challengeId={challengeId}
          serviceId={service.adTeamServiceId} onUnlockResult={onPatchUnlockResult} focusAfterUnlock={focusAfterPatchUnlock} />
      )}

      {snapshotDownload}
    </Stack>
  )
}
