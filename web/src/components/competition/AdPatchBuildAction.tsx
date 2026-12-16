import { Button, Group, Text } from '@mantine/core'
import { useContext, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR, { type ScopedMutator } from 'swr'
import { ReportProblem } from '@Components/ReportProblem'
import { assertJsonResponse, createChallengePollOwner } from '@Utils/ChallengePolling'
import { createOperationId, recoverAdServiceJob, waitForControlJob } from '@Utils/ControlJobs'
import { showErrorMsg } from '@Utils/Shared'
import { validDelay } from '@Utils/PatchActivity'
import { swrRequestPath } from '@Utils/ViewerIdentity'
import { CompletionPollSWRConfig, useCompletionPolling } from '@Hooks/useCompletionPolling'
import api from '@Api'
import { CooldownDescription } from './ServiceCooldown'

const revisionRoot = (gameId: number, challengeId: number) =>
  `/api/game/${gameId}/ad/challenges/${challengeId}/patch-revisions/`

// A rollback can make one revision inactive and another active. Refresh both
// saved and expanded builds without dropping the selected diff or ZIP draft.
export function invalidateServiceBuilds(mutate: ScopedMutator, gameId: number, challengeId: number, serviceId: number) {
  const root = revisionRoot(gameId, challengeId)
  return mutate((key) => {
    const path = swrRequestPath(key)
    return !!path && path.startsWith(root) && path.includes(`/build?service=${serviceId}&commit=`)
  }, undefined, { revalidate: true })
}

export function AdPatchBuildAction({
  gameId,
  challengeId,
  serviceId,
  revision,
  commitId,
}: {
  gameId: number
  challengeId: number
  serviceId: number
  revision: number
  commitId: string
}) {
  const { t } = useTranslation()
  const cooldownId = useContext(CooldownDescription)
  const pending = useRef<AbortController | null>(null)
  const reader = useMemo(createChallengePollOwner, [])
  const [sending, setSending] = useState(false)
  const [activating, setActivating] = useState(false)
  useEffect(
    () => () => {
      pending.current?.abort()
      reader.cancel()
    },
    [reader]
  )
  const key = `${revisionRoot(gameId, challengeId)}${revision}/build?service=${serviceId}&commit=${commitId}`
  const { data, error, mutate, isValidating } = useSWR(
    key,
    async () => {
      const controller = reader.begin()
      try {
        return assertJsonResponse(
          await api.game.adPatchBuild(gameId, challengeId, revision, serviceId, commitId, 'GET', undefined, {
            signal: controller.signal,
          })
        )
      } finally {
        reader.finish(controller)
      }
    },
    // Reopening owns a fresh read even when the prior panel just unmounted.
    { ...CompletionPollSWRConfig, revalidateOnMount: true, dedupingInterval: 0 }
  )
  useCompletionPolling({
    key,
    phase: 'build',
    enabled: true,
    data,
    error,
    isValidating,
    mutate,
    successDelay: (build) => (build.status === 'Queued' || build.status === 'Building' ? 15_000 : null),
  })
  const submit = async () => {
    if (!data?.available || pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setSending(true)
    try {
      const build = assertJsonResponse(
        await api.game.adPatchBuild(
          gameId,
          challengeId,
          revision,
          serviceId,
          commitId,
          'POST',
          data.attempt ?? undefined,
          { signal: controller.signal }
        )
      )
      if (!controller.signal.aborted) await mutate(build, { revalidate: false })
    } catch (cause) {
      if (!controller.signal.aborted) {
        showErrorMsg(cause, t)
        void mutate().catch(() => {})
      }
    } finally {
      pending.current = null
      if (!controller.signal.aborted) setSending(false)
    }
  }
  const delay = data?.publishAfterTicks
  const activate = async () => {
    if (cooldownId || !data?.canActivate || !data.attempt || pending.current) return
    const controller = new AbortController()
    const { signal } = controller
    const operation = createOperationId()
    pending.current = controller
    setActivating(true)
    try {
      let job
      try {
        job = (
          await api.game.activateAdPatch(gameId, challengeId, revision, serviceId, data.attempt, operation,
            { signal })
        ).data
      } catch (error) {
        job = await recoverAdServiceJob(error, gameId, serviceId, operation, 'AdActivate', signal)
      }
      await waitForControlJob(
        job,
        signal,
        async (id, signal) => (await api.game.gameAdResetJob(gameId, id, { signal })).data
      )
    } catch (error) {
      if (!signal.aborted) showErrorMsg(error, t)
    } finally {
      pending.current = null
      if (!signal.aborted) {
        setActivating(false)
        void mutate().catch(() => {})
      }
    }
  }
  if (error)
    return (
      <Button variant="subtle" size="xs" onClick={() => void mutate().catch(() => {})}>
        {t('game.ad.patch.reload_build', 'Reload build status')}
      </Button>
    )
  if (!data)
    return (
      <Text size="sm" role="status">
        {t('game.ad.patch.loading_build', 'Loading build status…')}
      </Text>
    )
  if (!data.available && !data.status)
    return (
      <Text size="sm" role="status">
        {t(
          'game.ad.patch.build_unavailable',
          'Build status is unavailable. Ask an organizer to check the challenge builder.'
        )}
      </Text>
    )
  const deployable = data.canActivate && !cooldownId
  const staged = cooldownId
    ? t('game.ad.patch.cooldown_build', 'Image verified. Wait for the service cooldown to end before deploying.')
    : !deployable
      ? t('game.ad.patch.deploy_unavailable', 'Image verified. Deployment is unavailable. Reload the build status to check again.')
      : t('game.ad.patch.staged', 'Image verified and ready to deploy. Your service is still running its current version.')
  const message = {
    Queued: t('game.ad.patch.queued', 'Build queued'),
    Building:
      data.phase === 'Preparing'
        ? t('game.ad.patch.preparing', 'Preparing verified build inputs…')
        : data.phase === 'Verifying'
          ? t('game.ad.patch.verifying', 'Verifying the built image…')
          : t('game.ad.patch.building', 'Building in an isolated container…'),
    Ready: data.staged
      ? staged
      : t('game.ad.patch.ready', 'Candidate ready. Your service is still running its current version.'),
    Failed: t('game.ad.patch.failed', 'Build failed. Your service keeps running.'),
    Replaced: t('game.ad.patch.replaced', 'Another revision is the current candidate.'),
  }
  const canBuild = !data.active && (!data.status || data.status === 'Failed' || data.status === 'Replaced')
  const failureMessages: Record<string, string> = {
    BuilderUnavailable: t(
      'game.ad.patch.failure.unavailable',
      'The isolated builder is unavailable. Ask an organizer to check the server prerequisites.'
    ),
    SourceRejected: t(
      'game.ad.patch.failure.source',
      'The saved source no longer passes the challenge policy. Refresh and upload an allowed patch.'
    ),
    PersistentVolumes: t(
      'game.ad.patch.build.persistent_volumes',
      'Hosted A&D ZIP-patch images must not declare persistent volumes',
    ),
    BaseUnavailable: t(
      'game.ad.patch.failure.base',
      'The approved starter image is unavailable. An organizer must restore it before retrying.'
    ),
    BaseImageTooLarge: t(
      'game.ad.patch.failure.base_size',
      'The approved build image exceeds the server limit. Ask an organizer to reduce the image or adjust the build budget.'
    ),
    OutputImageTooLarge: t(
      'game.ad.patch.failure.output_size',
      'The built image exceeds the server limit. Reduce generated files or ask an organizer to review the build budget.'
    ),
    BuildStorageExceeded: t(
      'game.ad.patch.failure.storage_limit',
      'The build exceeded its storage budget or the server has insufficient free space. Ask an organizer to review build capacity.'
    ),
    BuildMemoryExceeded: t(
      'game.ad.patch.failure.memory_limit',
      'The build exceeded its memory budget. Ask an organizer to review build capacity.'
    ),
    BuildCapacityUnavailable: t(
      'game.ad.patch.failure.capacity',
      'The server cannot safely fit this build within its resource budget. Ask an organizer to review build capacity.'
    ),
    BuildConfigurationInvalid: t(
      'game.ad.patch.failure.configuration',
      'The server build limits are inconsistent. An organizer must correct them before retrying.'
    ),
    RecipeRejected: t(
      'game.ad.patch.failure.recipe',
      'The organizer build recipe is missing or requires an unapproved base image.'
    ),
    CompilationFailed: t(
      'game.ad.patch.failure.compile',
      'The offline build failed. Check your patch against the starter build instructions.'
    ),
    ImageRejected: t('game.ad.patch.failure.image', 'The output image failed verification.'),
    BuildTimeout: t('game.ad.patch.failure.timeout', 'The build exceeded the five-minute limit.'),
    BuildStorageFailed: t('game.ad.patch.failure.storage', 'The build result could not be saved. Retry the build.'),
  }
  const waiting = !data.available && (data.status === 'Queued' || data.status === 'Building')
  return (
    <Group gap="xs">
      {data.active ? (
        <Text size="sm" role="status">
          {t('game.ad.patch.active', 'Your service is running this image.')}
        </Text>
      ) : data.status && (
        <Text size="sm" role="status">
          {waiting
            ? t('game.ad.patch.waiting_worker', 'Waiting for the challenge builder to reconnect.')
            : message[data.status]}
        </Text>
      )}
      {data.elapsedMs != null && Number.isFinite(data.elapsedMs) && (
        <Text size="xs" c="dimmed">
          {t('game.ad.patch.elapsed', 'Elapsed: {{seconds}} s', {
            seconds: Math.max(0, Math.floor(data.elapsedMs / 1000)),
          })}
        </Text>
      )}
      {data.status === 'Failed' && (
        <>
          <Text size="sm">
            {data.failureCode && Object.hasOwn(failureMessages, data.failureCode)
              ? failureMessages[data.failureCode]
              : t(
                  'game.ad.patch.failure.unknown',
                  'Retry the build. If it fails again, ask an organizer to check the builder.'
                )}
          </Text>
          {data.attempt && <ReportProblem reference={`ERR-${data.attempt}`} />}
        </>
      )}
      {data.status === 'Ready' && !data.active && !data.canActivate && !cooldownId && (
        <Button size="xs" variant="subtle" loading={isValidating} onClick={() => void mutate().catch(() => {})}>
          {t('game.ad.patch.reload_build', 'Reload build status')}
        </Button>
      )}
      {data.canActivate && validDelay(delay) && (
        <Text size="xs" c="dimmed" w="100%">
          {t('game.ad.patch.automatic_zip', 'Event rule — this ZIP is automatically shared after {{ticks}} completed ticks when deployment succeeds.', { ticks: delay })}
        </Text>
      )}
      {(data.canActivate || (cooldownId && data.status === 'Ready' && data.staged && !data.active)) && (
        <Button size="xs" disabled={!deployable} aria-describedby={cooldownId} loading={activating} onClick={() => void activate()}>
          {t('game.ad.patch.activate', 'Deploy revision {{number}}', { number: revision })}
        </Button>
      )}
      {data.available && canBuild && (
        <Button variant="default" size="xs" loading={sending} onClick={() => void submit()}>
          {t('game.ad.patch.build_revision', 'Build revision {{number}}', { number: revision })}
        </Button>
      )}
    </Group>
  )
}
