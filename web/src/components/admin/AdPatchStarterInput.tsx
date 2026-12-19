import { Button, FileInput, Group, Stack, Switch, Text } from '@mantine/core'
import { mdiUploadOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import api from '@Api'
import { CompletionPollSWRConfig, useCompletionPolling } from '@Hooks/useCompletionPolling'
import { showErrorMsg } from '@Utils/Shared'

interface Props {
  gameId: number
  challengeId: number
  started: boolean
  disabled: boolean
}

export function AdPatchStarterInput({ gameId, challengeId, started, disabled }: Props) {
  const { t } = useTranslation()
  const key = `/api/edit/games/${gameId}/challenges/${challengeId}/patch-starter`
  const { data, error, isValidating, mutate } = useSWR(
    key,
    async () => (await api.edit.getAdPatchStarter(gameId, challengeId)).data,
    CompletionPollSWRConfig
  )
  useCompletionPolling({
    key,
    phase: 'starter-image',
    enabled: !!data?.awaitingImageBuild && !started,
    data,
    error,
    isValidating,
    mutate,
    successDelay: () => 15_000,
  })
  const [file, setFile] = useState<File | null>(null)
  const [saving, setSaving] = useState(false)
  const [changingAccess, setChangingAccess] = useState(false)
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])

  const save = async () => {
    if (!file || disabled || data === undefined || error || pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setSaving(true)
    try {
      const response = await api.edit.putAdPatchStarter(gameId, challengeId, file, data?.treeId ?? null, {
        signal: controller.signal,
      })
      if (!controller.signal.aborted) {
        await mutate(response.data, { revalidate: false })
        setFile(null)
      }
    } catch (cause) {
      if (!controller.signal.aborted) {
        showErrorMsg(cause, t)
        setFile(null)
        void mutate()
      }
    } finally {
      pending.current = null
      if (!controller.signal.aborted) setSaving(false)
    }
  }
  const tooLarge = !!file && file.size > 72 * 1024 * 1024
  const locked = !!data && started
  const changeAccess = async (option: 'zipPatchEnabled' | 'allowStarterDownload' | 'shareDeployedZips', checked: boolean) => {
    if (!data || disabled || pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setChangingAccess(true)
    try {
      const response = await api.edit.setAdPatchAccess(gameId, challengeId, { [option]: checked }, { signal: controller.signal })
      if (!controller.signal.aborted) await mutate(response.data, { revalidate: false })
    } catch (cause) {
      if (!controller.signal.aborted) {
        showErrorMsg(cause, t)
        void mutate()
      }
    } finally {
      pending.current = null
      if (!controller.signal.aborted) setChangingAccess(false)
    }
  }
  return (
    <Stack gap="xs" data-ad-patch-starter>
      <FileInput
        label={t('admin.ad.patch_starter.label', 'Starter ZIP for team patches')}
        placeholder={t('admin.ad.team_patching.choose_zip', 'Choose a ZIP file…')}
        leftSection={<Icon path={mdiUploadOutline} size={0.8} aria-hidden="true" />}
        description={t('admin.ad.patch_starter.help_private', 'Register the original source with a Dockerfile at the root.')}
        accept=".zip,application/zip"
        clearable
        clearButtonProps={{ 'aria-label': t('admin.ad.patch_starter.clear', 'Clear selected starter ZIP') }}
        value={file}
        onChange={setFile}
        error={tooLarge && t('admin.ad.patch_starter.size', 'Choose a ZIP of 72 MiB or smaller.')}
        disabled={disabled || locked || saving || changingAccess || data === undefined || !!error}
      />
      {data && (
        <Stack gap="xs">
          <Switch label={t('admin.ad.patch_starter.zip_patch', 'Allow ZIP patches')}
            description={t('admin.ad.patch_starter.zip_patch_ssh', 'Teams submit their own service flag to unlock ZIP patching. Player SSH is disabled.')}
            checked={data.zipPatchEnabled} disabled={disabled || saving || changingAccess || !!error}
            onChange={event => void changeAccess('zipPatchEnabled', event.currentTarget.checked)} />
          <Switch label={t('admin.ad.patch_starter.allow_download', 'Allow Starter ZIP downloads')}
            checked={data.allowStarterDownload} disabled={disabled || saving || changingAccess || !!error}
            onChange={event => void changeAccess('allowStarterDownload', event.currentTarget.checked)} />
          {data.zipPatchEnabled && (
            <Switch label={t('admin.ad.patch_activity.share_zips', 'Share deployed ZIPs with other teams')}
              description={t('admin.ad.patch_activity.share_help', 'Requires starter access and By team visibility. Turning this off keeps deployment counts visible under the event rules.')}
              checked={data.shareDeployedZips ?? true} disabled={disabled || saving || changingAccess || !!error}
              onChange={event => void changeAccess('shareDeployedZips', event.currentTarget.checked)} />
          )}
        </Stack>
      )}
      {data && (
        <Text size="sm" role="status">
          {locked
            ? t('admin.ad.patch_starter.pinned', 'Game started · original tree {{tree}}', { tree: data.treeId.slice(0, 12) })
            : t('admin.ad.patch_starter.saved', 'Saved starter · tree {{tree}}', { tree: data.treeId.slice(0, 12) })}
        </Text>
      )}
      {data && (
        <Text size="sm" c="dimmed" style={{ overflowWrap: 'anywhere' }}>
          {data.runtimeImageRef
            ? t('admin.ad.patch_starter.image', 'Original image · {{image}}', { image: data.runtimeImageRef })
            : data.awaitingImageBuild && !started
              ? t('admin.ad.patch_starter.waiting_image', 'Build the challenge image before the game starts to save it as the original.')
              : t('admin.ad.patch_starter.no_image', 'An original runtime image was never recorded for this ZIP.')}
        </Text>
      )}
      <Text size="sm" c="dimmed">
        {t('admin.ad.patch_starter.stateless', 'Hosted A&D ZIP-patch services are stateless. Keep mutable state in bounded memory or recreate it at startup.')}
      </Text>
      {!!data?.sshSources?.length && <details>
        <summary>{t('admin.ad.patch_starter.ssh_sources', 'Registered SSH source files ({{count}})', { count: data.sshSources.length })}</summary>
        <ul>{data.sshSources.map(({ sourcePath, containerPath, retainContent, shareAfterClose, shareLineRangesAfterClose }) => (
          <li key={sourcePath} style={{ overflowWrap: 'anywhere' }}><code>{sourcePath}</code> → <code>{containerPath}</code>
            {retainContent && <> · {t('game.ad.patch.ssh_retained', 'Included in team recovery ZIPs')}</>}
            {shareLineRangesAfterClose
              ? <> · {t('game.ad.patch.archive_ranges_marked', 'Changed line ranges shared after close')}</>
              : shareAfterClose && <> · {t('game.ad.patch.archive_marked', 'File status shared after close when patch activity is enabled')}</>}
          </li>
        ))}</ul>
      </details>}
      {error ? (
        <Group>
          <Text size="sm" role="alert">{t('admin.ad.patch_starter.load_error', 'Could not load the saved starter.')}</Text>
          <Button variant="subtle" size="xs" onClick={() => void mutate()}>{t('common.retry', 'Retry')}</Button>
        </Group>
      ) : file && !locked && (
        <Group>
          <Button size="xs" loading={saving} disabled={disabled || changingAccess || tooLarge} onClick={() => void save()}>
            {data ? t('admin.ad.patch_starter.replace', 'Replace starter ZIP') : t('admin.ad.patch_starter.save', 'Save starter ZIP')}
          </Button>
        </Group>
      )}
    </Stack>
  )
}
