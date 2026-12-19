import { Button, Group, NumberInput, Radio, Stack, Text } from '@mantine/core'
import { mdiArrowRight, mdiFolderZipOutline, mdiLockOutline, mdiPencilOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useCallback, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal } from '@Components/AccessibleModal'
import { SectionCard } from '@Components/ui/SectionCard'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import { validDelay } from '@Utils/PatchActivity'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import api from '@Api'
import classes from './AdPatchActivitySetting.module.css'

type Mode = 'private' | 'totals' | 'team'
type Draft = { mode: Mode; ticks: number | string; revision: number; enableLive?: boolean }

export function AdPatchActivitySetting({ gameId, disabled }: { gameId: number; disabled: boolean }) {
  const { t } = useTranslation()
  const request = useCallback(
    async (signal: AbortSignal) => assertJsonResponse(await api.edit.getAdPatchActivityPolicy(gameId, { signal })),
    [gameId]
  )
  const { data, error, mutate } = useChallengePolling({
    key: `/api/edit/games/${gameId}/ad/patch-activity`,
    active: true,
    request,
    refreshInterval: 0,
  })
  const pending = useRef(false)
  const [saving, setSaving] = useState(false)
  const [draft, setDraft] = useState<Draft>()
  const mode: Mode = !data?.enabled ? 'private' : data.teamDelayTicks === undefined ? 'totals' : 'team'
  const allowed = draft?.enableLive ? data?.canEnableLive === true : data?.editable
  const stale = draft && (!allowed || draft.revision !== data?.revision)
  const locked = disabled || saving || stale || !allowed
  const delay = draft?.mode === 'team' && validDelay(draft.ticks) ? draft.ticks : undefined
  const changed = draft && (mode !== draft.mode || data?.teamDelayTicks !== delay)

  async function save() {
    if (pending.current || locked || !draft || !changed || (draft.mode === 'team' && !delay)) return
    pending.current = true
    setSaving(true)
    try {
      const response = await api.edit.setAdPatchActivityPolicy(
        gameId, draft.mode !== 'private', draft.revision, {}, delay, draft.enableLive
      )
      await mutate(assertJsonResponse(response), { revalidate: false })
      setDraft(undefined)
      showSuccessMsg(t('admin.ad.patch_activity.saved', 'Patch visibility saved.'))
    } catch (cause) {
      showErrorMsg(cause, t)
      void mutate()
    } finally {
      pending.current = false
      setSaving(false)
    }
  }

  if (error)
    return (
      <StatusAlert tone="error" action={
        <Button variant="default" onClick={() => void mutate()}>
          {t('admin.ad.patch_activity.retry', 'Reload patch activity setting')}
        </Button>
      }>
        {t('admin.ad.patch_activity.failed', 'Could not load patch visibility.')}
      </StatusAlert>
    )
  if (!data) return <LoadingState variant="inline" />
  const options = {
    private: [t('admin.ad.patch_activity.private', 'Private'), t('admin.ad.patch_activity.hidden', 'Teams see only their own deployments.')],
    totals: [t('admin.ad.patch_activity.totals', 'Totals only'), t('admin.ad.patch_activity.anonymous', 'Show anonymous counts after one more tick.')],
    team: [t('admin.ad.patch_activity.team', 'By team'), t('admin.ad.patch_activity.team_help', 'Show team names, ticks and counts within each division.')],
  }
  const title = t('admin.ad.patch_activity.label', 'ZIP patch activity')
  const scope = t('admin.ad.patch_activity.scope', 'Only hosted A&D challenges with ZIP patching.')
  const enable = t('admin.ad.patch_activity.enable', 'Enable team counts')
  const close = () => { if (!pending.current) setDraft(undefined) }
  return (
    <>
      <SectionCard
        title={title}
        icon={mdiFolderZipOutline}
        order={3}
        density="sm"
        description={scope}
        actions={data.editable ? (
          <Button size="xs" variant="default" leftSection={<Icon path={mdiPencilOutline} size={0.7} aria-hidden />}
            disabled={disabled || saving}
            onClick={() => setDraft({ mode, ticks: data.teamDelayTicks ?? 10, revision: data.revision })}>
            {t('admin.ad.patch_activity.edit', 'Edit visibility')}
          </Button>
        ) : data.canEnableLive === true ? (
          <Button size="xs" variant="default" disabled={disabled || saving}
            onClick={() => setDraft({ mode: 'team', ticks: 10, revision: data.revision, enableLive: true })}>
            {enable}
          </Button>
        ) : (
          <Group gap="xs">
            <Icon path={mdiLockOutline} size={0.7} aria-hidden />
            <Text size="sm">{t('admin.ad.patch_activity.locked', 'Visibility locked')}</Text>
          </Group>
        )}
      >
        <Group gap="xs">
          <Text size="sm" fw={600}>{options[mode][0]}</Text>
          <Text size="sm" c="dimmed">
            {mode === 'team'
              ? t('admin.ad.patch_activity.summary', 'Teams in the same division see counts after a {{ticks}}-tick delay.', { ticks: data.teamDelayTicks })
              : options[mode][1]}
          </Text>
        </Group>
      </SectionCard>
      <AccessibleModal opened={!!draft} title={title} onClose={close} closeButtonProps={{ disabled: saving }}>
        {draft?.enableLive && (
          <Stack gap="sm">
            <Text size="sm">{t('admin.ad.patch_activity.live_help', 'After 10 completed ticks, teams in the same division will see team names, deployment ticks and successful ZIP deployment counts. Only new deployments count.')}</Text>
            <Text size="sm">{t('admin.ad.patch_activity.live_lock', 'The 10-tick delay is locked during the event. Each challenge controls whether teams can download deployed ZIPs.')}</Text>
            {stale && <StatusAlert tone="error">{t('admin.ad.patch_activity.stale', 'Settings changed. Reopen to review the latest visibility.')}</StatusAlert>}
            <Group gap="xs" justify="end">
              <Button variant="default" disabled={saving} onClick={close}>{t('common.button.cancel', 'Cancel')}</Button>
              <Button loading={saving} disabled={locked} onClick={() => void save()}>{enable}</Button>
            </Group>
          </Stack>
        )}
        {draft && !draft.enableLive && (
          <Stack gap="sm" className={classes.editor}>
            <Text size="sm">{t('admin.ad.patch_activity.kickoff', 'Visibility locks at kickoff.')}</Text>
            <Radio.Group
              aria-label={t('admin.ad.patch_activity.visibility', 'Visibility')}
              value={draft.mode}
              onChange={value => setDraft({ ...draft, mode: value as Mode })}
            >
              <Stack gap="xs">
                {(['private', 'totals', 'team'] as const).map(key => (
                  <Radio key={key} value={key} disabled={locked} className={classes.option}
                    label={<Stack component="span" gap={2}>
                      <Text component="span" size="sm" fw={600}>{options[key][0]}</Text>
                      <Text component="span" size="sm" c="dimmed">{options[key][1]}</Text>
                    </Stack>}
                  />
                ))}
              </Stack>
            </Radio.Group>
            {draft.mode === 'team' && (
              <Stack gap="xs">
                <NumberInput
                  label={t('admin.ad.patch_activity.delay', 'Delay in completed ticks')}
                  min={1} max={10000} allowDecimal={false} allowNegative={false} clampBehavior="none"
                  disabled={locked}
                  value={draft.ticks}
                  onChange={ticks => setDraft({ ...draft, ticks })}
                  error={!delay && t('admin.ad.patch_activity.invalid', 'Enter a whole number from 1 to 10,000.')}
                />
                <div aria-live="polite">
                  {delay && (
                    <div className={classes.example}>
                      <div>
                        <Text size="xs">{t('admin.ad.patch_activity.example', 'Example deployment')}</Text>
                        <Text size="sm" fw={600}>{t('admin.ad.patch_activity.tick', 'Tick 10')}</Text>
                      </div>
                      <Icon path={mdiArrowRight} size={0.85} aria-hidden />
                      <div>
                        <Text size="xs">{t('admin.ad.patch_activity.visible', 'Visible to teams')}</Text>
                        <Text size="sm" fw={600}>{t('admin.ad.patch_activity.after', 'After tick {{tick}}', { tick: 10 + delay })}</Text>
                      </div>
                    </div>
                  )}
                </div>
              </Stack>
            )}
            {draft.mode !== 'private' && (
              <Text size="sm" c="dimmed">
                {t('admin.ad.patch_activity.archive', 'By team shares deployed ZIPs after the delay only for challenges that allow sharing and starter downloads.')}
              </Text>
            )}
            {stale && <StatusAlert tone="error">{t('admin.ad.patch_activity.stale', 'Settings changed. Reopen to review the latest visibility.')}</StatusAlert>}
            <Group gap="xs" justify="end" className={classes.actions}>
              <Button variant="default" disabled={saving} onClick={close}>{t('common.button.cancel', 'Cancel')}</Button>
              <Button loading={saving} disabled={locked || !changed || (draft.mode === 'team' && !delay)} onClick={() => void save()}>
                {t('admin.ad.patch_activity.apply', 'Save visibility')}
              </Button>
            </Group>
          </Stack>
        )}
      </AccessibleModal>
    </>
  )
}
