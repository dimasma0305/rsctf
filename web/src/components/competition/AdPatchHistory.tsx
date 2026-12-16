import { Button, Group, Stack, Text } from '@mantine/core'
import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { downloadBlob } from '@Utils/ApiHelper'
import { assertJsonResponse, challengePollRetryDelay, createChallengePollOwner } from '@Utils/ChallengePolling'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { showErrorMsg } from '@Utils/Shared'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import api, { type AdPatchPreview, type AdPatchRevision } from '@Api'
import { AdPatchBuildAction } from './AdPatchBuildAction'
import { AdPatchChangeList } from './AdPatchChangeList'
import { AdPatchSshComparison } from './AdPatchSshComparison'

interface Props {
  savedRevision?: AdPatchRevision
  onSaved: (revision: AdPatchRevision) => void
  compareSsh: boolean
  gameId: number
  challengeId: number
  serviceId: number
  file: File | null
  report: AdPatchPreview | null
  saving: boolean
  setSaving: (saving: boolean) => void
}

export function AdPatchHistory({
  gameId, challengeId, serviceId, file, report, saving, setSaving, compareSsh, savedRevision, onSaved,
}: Props) {
  const { t } = useTranslation()
  const [before, setBefore] = useState<number>()
  const [selected, setSelected] = useState<number>()
  const detailId = useId()
  const selectedButton = useRef<HTMLButtonElement>(null)
  const retryAfter = useRef(0)
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])
  const request = useCallback(
    async (signal: AbortSignal) =>
      assertJsonResponse(await api.game.listAdPatchRevisions(gameId, challengeId, before, { signal })),
    [gameId, challengeId, before]
  )
  const { data, error, mutate } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/patch-revisions:${serviceId}:${before ?? 'latest'}`,
    active: true,
    refreshInterval: 0,
    request,
  })
  const head = data?.[0]
  const current = data?.find(row => row.revision === selected)
  const outdated = !!report && (head?.revision ?? 0) > report.baseRevision
  const changed =
    report &&
    (report.comparisonRevision !== undefined && !outdated
      ? report.changes.length > 0
      : report.candidateTree !== (head?.treeId ?? report.starterTree))
  const save = async () => {
    if (!file || !report || report.patchAllowed !== true || !data || before || error || outdated || pending.current)
      return
    const controller = new AbortController()
    pending.current = controller
    setSaving(true)
    try {
      const saved = assertJsonResponse(
        await api.game.saveAdPatchRevision(gameId, challengeId, serviceId, file, report.baseRevision, {
          signal: controller.signal,
        })
      )
      if (controller.signal.aborted) return
      onSaved(saved)
      await mutate()
    } catch (cause) {
      if (!controller.signal.aborted) {
        showErrorMsg(cause, t)
        void mutate().catch(() => {})
      }
    } finally {
      pending.current = null
      if (!controller.signal.aborted) setSaving(false)
    }
  }
  return (
    <Stack gap="xs">
      {!error &&
        data &&
        file &&
        !savedRevision &&
        changed &&
        !before &&
        (outdated ? (
          <Text size="sm" role="status">
            {t('game.ad.patch.recompare', 'A teammate saved a revision. Compare files again before saving.')}
          </Text>
        ) : (
          <Group>
            <Button size="xs" loading={saving} disabled={report?.patchAllowed !== true} onClick={() => void save()}>
              {t('game.ad.patch.save_revision', 'Save private revision')}
            </Button>
          </Group>
        ))}
      {savedRevision && (
        <Stack gap="xs" role="region" aria-label={t('game.ad.patch.saved_build', 'Saved revision build')}>
          <Text size="sm" role="status">
            {t('game.ad.patch.saved_revision', 'Revision {{number}} saved. Your service keeps running.', {
              number: savedRevision.revision,
            })}
          </Text>
          <Text size="xs" c="dimmed">
            {t(
              'game.ad.patch.build_deploy_note',
              'Building does not change your live service. Deploy the verified revision when you are ready.'
            )}
          </Text>
          <AdPatchBuildAction
            key={savedRevision.commitId}
            {...{ gameId, challengeId, serviceId }}
            revision={savedRevision.revision}
            commitId={savedRevision.commitId}
          />
        </Stack>
      )}
      {error && (
        <Button size="xs" variant="subtle" onClick={() => void mutate().catch(() => {})}>
          {t('game.ad.patch.history_retry', 'Reload revision history')}
        </Button>
      )}
      {!error && data && (data.length > 0 || before) && (
        <details
          onToggle={(event) => {
            if (!event.currentTarget.open) setSelected(undefined)
          }}
        >
          <summary>{t('game.ad.patch.history', 'Team revision history')}</summary>
          {/* Keep all selectors above the async result so a late download or
              build action cannot displace the next revision during a click. */}
          <Stack gap={2} mah="min(36vh, 20rem)" style={{ overflowY: 'auto' }}>
            {data.map((r) => (
              <Group key={r.revision} gap="xs" style={{ flexShrink: 0 }}>
                <Button
                  size="xs"
                  ref={selected === r.revision ? selectedButton : undefined}
                  variant={selected === r.revision ? 'default' : 'subtle'}
                  aria-controls={selected === r.revision ? detailId : undefined}
                  aria-expanded={selected === r.revision}
                  onClick={() => setSelected(selected === r.revision ? undefined : r.revision)}
                >
                  {t('game.ad.patch.revision_changes', 'Changes in revision {{number}}', { number: r.revision })}
                </Button>
                <Text size="sm">
                  <code>{r.commitId.slice(0, 12)}</code> ·{' '}
                  <time dateTime={new Date(r.createdAt).toISOString()}>{new Date(r.createdAt).toLocaleString()}</time>
                </Text>
              </Group>
            ))}
          </Stack>
          {current && (
            <Stack gap="xs" id={detailId} key={current.commitId}>
              <Text size="sm" fw={600}>
                {t('game.ad.patch.revision_changes', 'Changes in revision {{number}}', { number: current.revision })}
              </Text>
              <RevisionChanges
                retryAfter={retryAfter}
                compareSsh={compareSsh}
                gameId={gameId}
                challengeId={challengeId}
                serviceId={serviceId}
                revision={current.revision}
                commitId={current.commitId}
                showBuild={savedRevision?.commitId !== current.commitId}
                focusSelection={() => selectedButton.current?.focus({ preventScroll: true })}
              />
            </Stack>
          )}
          <Group gap="xs">
            {before && (
              <Button size="xs" variant="subtle" onClick={() => setBefore(undefined)}>
                {t('game.ad.patch.latest', 'Latest revisions')}
              </Button>
            )}
            {data.length > 0 && data[data.length - 1].revision > 1 && (
              <Button
                size="xs"
                variant="subtle"
                disabled={saving}
                onClick={() => setBefore(data[data.length - 1].revision)}
              >
                {t('game.ad.patch.older', 'Older revisions')}
              </Button>
            )}
          </Group>
        </details>
      )}
    </Stack>
  )
}

type ChangeRead = 'loading' | 'retrying' | 'failed' | AdPatchPreview['changes']

// A diff belongs only to the expanded commit. Keep the server's rate-limit
// deadline in the parent, but discard the private result when the row closes.
function useRevisionChanges(gameId: number, challengeId: number, revision: number, retryAfter: React.RefObject<number>) {
  const [result, setResult] = useState<ChangeRead>('loading')
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    const owner = createChallengePollOwner()
    let retries = 0
    const read = async () => {
      const controller = owner.begin()
      const { signal } = controller
      try {
        const response = await api.game.getAdPatchRevisionChanges(gameId, challengeId, revision, { signal })
        if (!signal.aborted) setResult(assertJsonResponse(response))
      } catch (cause) {
        if (signal.aborted) return
        // A throttled, still-open row can outlive the fast retry budget.
        // Keep one cancellable timer and respect longer Retry-After values.
        const limited = httpErrorStatus(cause) === 429
        const delay = challengePollRetryDelay(cause, retries, Math.random, Date.now(), limited ? 15_000 : undefined)
        if (delay === null) {
          setResult('failed')
          return
        }
        retries += 1
        if (limited) retryAfter.current = Date.now() + delay
        setResult('retrying')
        owner.schedule(delay, read)
      } finally {
        owner.finish(controller)
      }
    }
    // Skip intermediate rows during a quick keyboard or pointer sequence.
    const remaining = retryAfter.current - Date.now()
    setResult(remaining > 0 ? 'retrying' : 'loading')
    owner.schedule(Math.max(remaining, attempt ? 0 : 450), read)
    return owner.cancel
  }, [gameId, challengeId, revision, retryAfter, attempt])
  return { result, reload: () => setAttempt((value) => value + 1) }
}

function RevisionChanges({
  focusSelection,
  retryAfter,
  compareSsh,
  gameId,
  challengeId,
  serviceId,
  revision,
  commitId,
  showBuild,
}: Pick<Props, 'gameId' | 'challengeId' | 'serviceId' | 'compareSsh'> & {
  revision: number
  commitId: string
  showBuild: boolean
  retryAfter: React.RefObject<number>
  focusSelection: () => void
}) {
  const { t } = useTranslation()
  const [downloading, setDownloading] = useState(false)
  const { result, reload } = useRevisionChanges(gameId, challengeId, revision, retryAfter)
  if (result === 'failed')
    return (
      <Button size="xs" variant="subtle" onClick={() => { focusSelection(); reload() }}>
        {t('game.ad.patch.changes_retry', 'Reload file changes')}
      </Button>
    )
  if (typeof result === 'string')
    return (
      <Text size="sm" role="status">
        {result === 'retrying'
          ? t('game.ad.patch.compare_retry', 'Comparison is busy. We’ll retry automatically.')
          : t('game.ad.patch.loading_changes', 'Loading file changes…')}
      </Text>
    )
  return (
    <>
      <AdPatchChangeList changes={result} />
      {compareSsh && (
        <AdPatchSshComparison
          key={`${serviceId}:${commitId}`}
          {...{ gameId, challengeId, serviceId, revision, commitId }}
        />
      )}
      {showBuild && <AdPatchBuildAction key={commitId} {...{ gameId, challengeId, serviceId, revision, commitId }} />}
      <Group>
        <Button
          size="xs"
          variant="default"
          loading={downloading}
          onClick={() =>
            void downloadBlob(
              `patch-revision:${serviceId}:${commitId}`,
              () => api.game.downloadAdPatchRevision(gameId, challengeId, revision, commitId),
              setDownloading,
              t,
              `patch-revision-${revision}.zip`
            )
          }
        >
          {t('game.ad.patch.download_revision', 'Download revision {{number}} ZIP', { number: revision })}
        </Button>
      </Group>
    </>
  )
}
