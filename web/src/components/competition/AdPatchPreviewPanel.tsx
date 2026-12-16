import { Button, FileInput, Group, Input, NativeSelect, Stack, Text } from '@mantine/core'
import { mdiDownload, mdiFolderOutline, mdiInformationOutline, mdiLockOutline, mdiZipBoxOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { type FormEvent, useCallback, useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { FlagInput } from '@Components/FlagInput'
import { downloadBlob } from '@Utils/ApiHelper'
import { assertJsonResponse, challengePollRetryDelay, isAbortError, isChallengePollRetryable } from '@Utils/ChallengePolling'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { LoadingState } from '@Components/ui/LoadingState'
import { type FlagVerdictKind } from '@Utils/FlagVerdict'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import api, { type AdPatchPreview, type AdPatchRevision } from '@Api'
import panel from '@Styles/CompetitionPanel.module.css'
import { AdPatchActivity } from './AdPatchActivity'
import { AdPatchChangeList } from './AdPatchChangeList'
import { AdPatchHistory } from './AdPatchHistory'
import { DevQaUploads } from './DevQaUploads'
import classes from './AdPatchPreviewPanel.module.css'

export interface PatchUnlockResult {
  kind: FlagVerdictKind
  focusTarget: () => HTMLInputElement | HTMLButtonElement | null
}

interface PatchSelection {
  savedRevision?: AdPatchRevision
  file: File | null
  base: 'latest' | 'starter'
  report: AdPatchPreview | null
}

export interface PatchDrafts {
  scope: string
  flags: Map<number, string>
  uploads: Map<number, PatchSelection>
}

const emptySelection: PatchSelection = { file: null, base: 'latest', report: null }

interface AdPatchPreviewPanelProps {
  currentRound: number
  compareSsh?: boolean
  drafts?: PatchDrafts
  gameId: number
  challengeId: number
  serviceId: number
  onUnlockResult?: (result: PatchUnlockResult) => void
  focusAfterUnlock?: FlagVerdictKind
}

export function AdPatchPreviewPanel({
  currentRound,
  compareSsh = false,
  drafts,
  gameId,
  challengeId,
  serviceId,
  onUnlockResult,
  focusAfterUnlock,
}: AdPatchPreviewPanelProps) {
  const { t } = useTranslation()
  const request = useCallback(
    async (signal: AbortSignal) =>
      assertJsonResponse(await api.game.getAdPatchPreviewInfo(gameId, challengeId, { signal })),
    [gameId, challengeId]
  )
  const { data, error, mutate, isValidating } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/patch-preview/${serviceId}`,
    active: true,
    recoverInterruptedRead: true,
    slowRecoveryMs: 15_000,
    refreshInterval: (access) => (access?.zipPatchEnabled && !access.patchUnlocked ? 15_000 : 0),
    request,
  })
  const [selection, setSelection] = useState(() => drafts?.uploads.get(serviceId) ?? emptySelection)
  const [sharingDelay, setSharingDelay] = useState<number>()
  const maxBytes = data?.maxZipBytes ?? 72 * 1024 * 1024
  const { file, base } = selection
  const report = selection.report?.starterTree === data?.treeId ? selection.report : null
  const select = (next: PatchSelection) => {
    setSelection(next)
    if (next.file && next.file.size <= maxBytes) drafts?.uploads.set(serviceId, next)
    else drafts?.uploads.delete(serviceId)
  }
  const [busy, setBusy] = useState(false)
  const [retrying, setRetrying] = useState(false)
  const [saving, setSaving] = useState(false)
  const [downloading, setDownloading] = useState(false)
  const [flag, setFlag] = useState(() => drafts?.flags.get(serviceId) ?? '')
  const updateFlag = (value: string) => {
    setFlag(value)
    if (value) drafts?.flags.set(serviceId, value)
    else drafts?.flags.delete(serviceId)
  }
  const [unlocking, setUnlocking] = useState(false)
  const [testing, setTesting] = useState(false)
  const flagInputRef = useRef<HTMLInputElement>(null)
  const uploadInputRef = useRef<HTMLButtonElement>(null)
  const uploadId = useId()
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])
  const status = httpErrorStatus(error)
  const denied = status === 401 || status === 403 || status === 404
  useEffect(() => {
    if (denied || data === null || data?.zipPatchEnabled === false || data?.patchUnlocked) {
      drafts?.flags.delete(serviceId)
      setFlag('')
    }
    if (denied || data === null || data?.zipPatchEnabled === false || data?.patchUnlocked === false) {
      if (busy) {
        pending.current?.abort()
        setRetrying(false)
        setBusy(false)
      }
      drafts?.uploads.delete(serviceId)
      setSelection(emptySelection)
    }
  }, [busy, data, denied, drafts, serviceId])

  const submitUnlock = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const proof = flag.trim()
    if (!proof || pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setUnlocking(true)
    try {
      await api.game.unlockAdPatch(gameId, challengeId, proof, { signal: controller.signal })
    } catch (cause) {
      if (controller.signal.aborted) return
      if (httpErrorStatus(cause) === 400 && onUnlockResult) {
        onUnlockResult({ kind: 'wrong', focusTarget: () => flagInputRef.current })
      } else {
        showErrorMsg(cause, t)
      }
      return
    } finally {
      pending.current = null
      if (!controller.signal.aborted) setUnlocking(false)
    }
    if (controller.signal.aborted) return
    updateFlag('')
    onUnlockResult?.({ kind: 'success', focusTarget: () => uploadInputRef.current })
    // The unlock response already committed the change. Refresh the rest of
    // the access record while the result is shown.
    void mutate((access) => access && { ...access, patchUnlocked: true }).catch((cause) => {
      if (!controller.signal.aborted) showErrorMsg(cause, t)
    })
  }

  if (denied) return null
  const recovering = isChallengePollRetryable(error)
  const notice = error && !isAbortError(error) && (
    <StatusAlert tone="warning" action={
      <Button size="xs" variant="default" loading={isValidating} onClick={() => void mutate()}>
        {t('game.ad.patch.retry', 'Retry patch preview')}
      </Button>
    }>
      {recovering
        ? t('game.ad.patch.preview_recovering', 'Patch settings could not refresh. Retrying automatically.')
        : t('game.ad.patch.preview_failed', 'Could not load patch settings. Try again.')}
    </StatusAlert>
  )
  if (!data || (error && !recovering && !isAbortError(error))) {
    return notice || (data === undefined ? <LoadingState variant="inline" /> : null)
  }
  const downloadStarter = data.allowStarterDownload && (
    <Button
      size="xs"
      variant="subtle"
      className={classes.download}
      leftSection={<Icon path={mdiDownload} size={0.7} aria-hidden="true" />}
      loading={downloading}
      onClick={() =>
        void downloadBlob(
          `patch-starter:${gameId}:${challengeId}`,
          () => api.game.downloadAdPatchStarter(gameId, challengeId),
          setDownloading,
          t,
          'starter.zip'
        )
      }
    >
      {t('game.ad.patch.download', 'Download starter ZIP')}
    </Button>
  )
  if (!data.zipPatchEnabled) return <>{notice}{downloadStarter}</>
  const policy = data.patchPolicy
  const playtest = import.meta.env.DEV && data.devPlaytest === true
  const runPlaytest = async () => {
    if (!playtest || pending.current) return
    const controller = new AbortController()
    const { signal } = controller
    pending.current = controller
    setTesting(true)
    try {
      if (!data.patchUnlocked) {
        await api.game.unlockDevPlaytest(gameId, challengeId, data.treeId, { signal })
        if (signal.aborted) return
        updateFlag('')
        showSuccessMsg(t('game.ad.patch.dev_unlocked', 'Playtest unlocked. Admin action logged.'))
        await mutate()
      } else if (data.allowStarterDownload) {
        const { makePlaytestZip } = await import('./AdPlaytestPatch')
        const starter = await api.game.downloadAdPatchStarter(gameId, challengeId, { signal })
        const candidate = await makePlaytestZip(starter.data, challengeId, policy?.editableDirectory)
        if (signal.aborted) return
        select({ file: candidate, base: 'starter', report: null })
        showSuccessMsg(t('game.ad.patch.dev_ready', 'Test ZIP ready. Compare files before saving.'))
      }
    } catch (cause) {
      if (!signal.aborted) showErrorMsg(cause, t)
    } finally {
      pending.current = null
      if (!signal.aborted) setTesting(false)
    }
  }
  const rules = policy && (
    <div className={panel.section}>
      <dl className={classes.ruleGrid}>
        <dt className={panel.label}>
          <Icon path={mdiFolderOutline} size={0.7} aria-hidden="true" />
          {t('game.ad.patch.edit_only', 'Edit only files under')}
        </dt>
        <dd>
          <code className={panel.value}>{policy.editableDirectory}/</code>
        </dd>
        {policy.protectedFiles.length > 0 && (
          <>
            <dt className={panel.label}>
              <Icon path={mdiLockOutline} size={0.7} aria-hidden="true" />
              {t('game.ad.patch.keep_files', 'Keep unchanged:')}
            </dt>
            <dd>
              {policy.protectedFiles.slice(0, 3).map((path) => (
                <code key={path} className={panel.value}>
                  {path}
                </code>
              ))}
              {policy.protectedFiles.length > 3 && (
                <details>
                  <summary>
                    {t('game.ad.patch.more_protected', 'More protected files ({{count}})', {
                      count: policy.protectedFiles.length - 3,
                    })}
                  </summary>
                  {policy.protectedFiles.slice(3).map((path) => (
                    <code key={path} className={panel.value}>
                      {path}
                    </code>
                  ))}
                </details>
              )}
            </dd>
          </>
        )}
      </dl>
      {policy.preserveExecutablePermissions && (
        <div className={`${panel.divider} ${panel.label}`}>
          {t(
            'game.ad.patch.preserve_executable_permissions',
            'Keep executable permissions unchanged for starter files. New files must be non-executable.'
          )}
        </div>
      )}
    </div>
  )
  if (!data.patchUnlocked) {
    return (
      <Stack gap="sm" data-ad-patch-preview className={classes.root}>
        {notice}
        {rules}
        <Stack gap="xs">
          <Text size="sm">
            {t(
              'game.ad.patch.locked',
              'Recover a recent flag from your own service and submit it to unlock ZIP patching for your team.'
            )}
          </Text>
          {data.starterDownloadAfterUnlock && (
            <div className={panel.label}>
              {t('game.ad.patch.download_after', 'Your starter ZIP becomes available after unlock.')}
            </div>
          )}
        </Stack>
        <form onSubmit={submitUnlock}>
          <Stack gap="sm">
            <FlagInput
              ref={flagInputRef}
              w="100%"
              challengeId={challengeId}
              maxLength={128}
              value={flag}
              disabled={unlocking || testing}
              data-autofocus={(focusAfterUnlock === 'wrong' && !unlocking) || undefined}
              onChange={(event) => updateFlag(event.currentTarget.value)}
            />
            <Button
              type="submit"
              leftSection={<Icon path={mdiLockOutline} size={0.7} aria-hidden="true" />}
              disabled={!flag.trim() || testing}
              loading={unlocking}
            >
              {t('game.ad.patch.unlock', 'Unlock ZIP patching')}
            </Button>
          </Stack>
        </form>
        {playtest && (
          <Stack gap="xs" className={panel.section}>
            <Text size="sm">{t('game.ad.patch.dev_notice', 'Dev admin only. Unlock ZIP patching for Playtest on this challenge. This action is logged and awards no points.')}</Text>
            <Button variant="default" disabled={unlocking} loading={testing} onClick={() => void runPlaytest()}>
              {t('game.ad.patch.dev_unlock', 'Unlock for Playtest')}
            </Button>
          </Stack>
        )}
        {downloadStarter && <Group gap="xs">{downloadStarter}</Group>}
      </Stack>
    )
  }
  const mib = maxBytes / (1024 * 1024)
  const tooLarge = !!file && file.size > maxBytes
  const preview = async () => {
    if (!file || tooLarge || pending.current) return
    const controller = new AbortController()
    pending.current = controller
    select({ file, base, report: null })
    setBusy(true)
    try {
      const { signal } = controller
      const compare = () => api.game.previewAdPatch(gameId, challengeId, file, { base, signal })
      // This POST only computes a diff. Never replay a save, build or deployment.
      const response = await compare().catch(async (cause: unknown) => {
        if (signal.aborted || httpErrorStatus(cause) !== 429) throw cause
        const delay = challengePollRetryDelay(cause, 0)
        if (delay === null || delay > 30_000) throw cause
        setRetrying(true)
        await new Promise<void>((resolve, reject) => {
          const timer = window.setTimeout(resolve, delay + Math.round(Math.random() * 500))
          signal.addEventListener('abort', () => {
            window.clearTimeout(timer)
            reject(cause)
          }, { once: true })
        })
        signal.throwIfAborted()
        setRetrying(false)
        return compare()
      })
      if (!signal.aborted) select({ file, base, report: assertJsonResponse(response) })
    } catch (cause) {
      if (!controller.signal.aborted) showErrorMsg(cause, t)
    } finally {
      pending.current = null
      if (!controller.signal.aborted) {
        setRetrying(false)
        setBusy(false)
      }
    }
  }
  return (
    <Stack gap="sm" data-ad-patch-preview className={classes.root}>
      {notice}
      {rules}
      {playtest && gameId === 1 && challengeId === 2 && data.allowStarterDownload && (
        <DevQaUploads gameId={gameId} challengeId={challengeId} />
      )}
      <Stack gap="xs">
        <div className={panel.header}>
          <Input.Label htmlFor={uploadId} className={panel.title}>
            {t('game.ad.patch.label', 'Preview a patch ZIP')}
          </Input.Label>
          {downloadStarter}
        </div>
        {playtest && data.allowStarterDownload && !file && (
          <Button variant="default" loading={testing} onClick={() => void runPlaytest()}>
            {t('game.ad.patch.dev_sample', 'Create test ZIP from starter')}
          </Button>
        )}
        <FileInput
          id={uploadId}
          ref={uploadInputRef}
          data-autofocus={focusAfterUnlock === 'success' || undefined}
          placeholder={t('game.ad.patch.choose_zip', 'Choose patch ZIP')}
          inputWrapperOrder={['input', 'description', 'error']}
          description={<>
            {t('game.ad.patch.zip_format', 'Upload the full build context with Dockerfile at the ZIP root (up to {{mib}} MiB).', { mib })}
            {sharingDelay !== undefined && (
              <Text component="span" display="block" inherit fw={600} mt="xs" aria-live="polite">
                {t('game.ad.patch.upload_sharing',
                  'This ZIP becomes available to other teams in your division automatically {{ticks}} ticks after a successful deployment.',
                  { ticks: sharingDelay })}
              </Text>
            )}
          </>}
          accept=".zip,application/zip"
          leftSection={<Icon path={mdiZipBoxOutline} size={0.9} aria-hidden="true" />}
          classNames={{ input: classes.upload, placeholder: classes.choose, description: panel.label }}
          valueComponent={() => <bdi>{file?.name}</bdi>}
          clearable
          disabled={busy || saving || testing}
          value={file}
          clearButtonProps={{
            className: classes.clear,
            'aria-label': t('game.ad.patch.clear', 'Clear selected patch ZIP'),
          }}
          error={
            tooLarge
              ? t('game.ad.patch.zip_too_large', 'Choose a ZIP of {{mib}} MiB or smaller.', { mib })
              : report && report.patchAllowed !== true && (
                  <Text component="span" inherit c="var(--mantine-color-text)" role="alert">
                    {report.patchAllowed === false
                      ? t(
                          'game.ad.patch.protected_edit',
                          'This ZIP violates the patch rules above. Check protected files, paths, and executable permissions against the starter ZIP, then choose the corrected ZIP and compare again.'
                        )
                      : t('game.ad.patch.policy_unchecked', 'Patch rules could not be checked. Compare files again before saving.')}
                  </Text>
                )
          }
          onChange={(next) => select({ file: next, base, report: null })}
        />
      </Stack>
      {data.starterDownloadAfterUnlock === false && !data.allowStarterDownload && (
        <div className={panel.label}>
          {t('game.ad.patch.no_starter', 'Starter ZIP downloads are disabled for this challenge.')}
        </div>
      )}
      {file && (
        <div className={classes.compare}>
          <NativeSelect
            label={t('game.ad.patch.compare_with', 'Compare with')}
            value={base}
            disabled={busy || saving}
            data={[
              { value: 'latest', label: t('game.ad.patch.latest_team_source', 'Latest team revision') },
              { value: 'starter', label: t('game.ad.patch.original', 'Starter ZIP') },
            ]}
            onChange={(event) => select({ file, base: event.currentTarget.value === 'starter' ? 'starter' : 'latest', report: null })}
          />
          <Button loading={busy} disabled={tooLarge || saving} onClick={() => void preview()}>
            {t('game.ad.patch.compare', 'Compare files')}
          </Button>
        </div>
      )}
      {retrying && (
        <Text size="sm" role="status">
          {t('game.ad.patch.compare_retry', 'Comparison is busy. We’ll retry automatically.')}
        </Text>
      )}
      <div className={`${classes.deployNote} ${panel.label}`}>
        <Icon path={mdiInformationOutline} size={0.7} aria-hidden="true" />
        {t(
          'game.ad.patch.deploy_step',
          'Saving builds your revision privately. Only deployment changes your running service.'
        )}
      </div>
      {report && (
        <>
          <Text size="sm" role="status">
            {report.comparisonRevision
              ? t('game.ad.patch.compared_revision', 'Compared with revision {{number}}.', {
                  number: report.comparisonRevision,
                })
              : t('game.ad.patch.compared_starter', 'Compared with the starter ZIP.')}{' '}
            {report.changes.length
              ? t('game.ad.patch.count', 'Files changed: {{count}}', { count: report.changes.length })
              : t('game.ad.patch.no_changes', 'No files changed.')}
          </Text>
          <AdPatchChangeList changes={report.changes} />
        </>
      )}
      <AdPatchHistory
        savedRevision={report ? selection.savedRevision : undefined}
        onSaved={(savedRevision) => select({ ...selection, savedRevision })}
        compareSsh={compareSsh}
        gameId={gameId}
        challengeId={challengeId}
        serviceId={serviceId}
        file={file}
        report={report}
        saving={saving}
        setSaving={setSaving}
      />
      <AdPatchActivity gameId={gameId} challengeId={challengeId} serviceId={serviceId}
        currentRound={currentRound} onSharingDelay={setSharingDelay} />
    </Stack>
  )
}
