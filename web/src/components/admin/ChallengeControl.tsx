import { Button, Group, Paper, Select, Stack, Text, TextInput } from '@mantine/core'
import { memo, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import api, {
  ChallengeType, type ChallengeControlAction, type ChallengeControlPreview,
  type ChallengeEditDetailModel, type ChallengeScoreDecision, Role,
} from '@Api'
import { AccessibleModal } from '@Components/AccessibleModal'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { useUser } from '@Hooks/useUser'
import { bonusWait } from '@Utils/BloodPreview'
import { validControlHistory, validControlPreview } from '@Utils/ChallengeControl'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import { getServerNowMilliseconds, useServerNow } from '@Utils/ServerClock'
import { showSuccessMsg, tryGetErrorMsg, useChallengeTypeLabelMap } from '@Utils/Shared'

interface Props {
  gameId: number
  challengeId: number
  challenge: ChallengeEditDetailModel
  disabled: boolean
  onSaved: () => void
}

type Operation = ChallengeControlAction['action']
const labels = {
  Reset: 'admin.controls.reset', Restore: 'admin.controls.restore',
  Live: 'admin.controls.live', ChangeType: 'admin.controls.type',
} as const

const Standings = memo(function Standings({ teams }: Pick<ChallengeControlPreview, 'teams'>) {
  const { t } = useTranslation()
  const rank = (n: number) => n ? `#${n}` : t('admin.bonus.unranked')
  const format = (points: number) => Number(points.toFixed(4))
  if (!teams.length) return <Text size="sm">{t('admin.bonus.empty')}</Text>
  return (
    <Stack role="region" aria-label={t('admin.bonus.standings')} tabIndex={0} gap="xs"
      mah="36dvh" style={{ overflowY: 'auto', overflowWrap: 'anywhere' }}>
      {teams.map(row => (
        <Paper key={row.teamId} p="sm" withBorder>
          <Group justify="space-between" gap="xs">
            <Text fw={600}>{row.name}</Text>
            <Text size="sm">{rank(row.rank)} → {rank(row.newRank)}</Text>
          </Group>
          <Text size="sm">{t('admin.controls.points', {
            before: format(row.points.settled), after: format(row.next.settled), live: format(row.live.settled),
          })}</Text>
          {(row.points.settled !== row.points.projected || row.next.settled !== row.next.projected ||
            row.live.settled !== row.live.projected) && (
            <Text size="sm">{t('admin.controls.projected', {
              before: format(row.points.projected), after: format(row.next.projected), live: format(row.live.projected),
            })}</Text>
          )}
          <Text size="sm">{t('admin.bonus.overall', {
            before: row.overall.toFixed(4), after: row.newOverall.toFixed(4),
          })}</Text>
        </Paper>
      ))}
    </Stack>
  )
})

function ControlDialog({ gameId, challengeId, challenge, onSaved, close }: Props & { close: () => void }) {
  const { t } = useTranslation()
  const types = useChallengeTypeLabelMap()
  const typeName = (type: ChallengeType) => types.get(type)?.name ?? type
  const [action, setAction] = useState<Operation>(challenge.isEnabled ? 'Reset' : 'ChangeType')
  const [target, setTarget] = useState<ChallengeType | null>(null)
  const [history, setHistory] = useState<ChallengeScoreDecision[]>([])
  const [snapshot, setSnapshot] = useState<string | null>(null)
  const [offset, setOffset] = useState(0)
  const [reload, setReload] = useState(0)
  const [loading, setLoading] = useState(true)
  const [reason, setReason] = useState('')
  const [preview, setPreview] = useState<ChallengeControlPreview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [historyError, setHistoryError] = useState(false)
  const [lastRequest, setLastRequest] = useState<number | null>(null)
  const guard = useRef(false)
  const cancel = useRef<HTMLButtonElement>(null)
  const now = useServerNow().valueOf()
  const wait = bonusWait(lastRequest, now)
  const expired = preview && preview.expiresAt <= now
  const typeChange = action === 'ChangeType'
  const blocked = typeChange ? challenge.isEnabled : !challenge.isEnabled
  const active = history.find(item => item.active)
  const selected = history.find(item => item.id === snapshot && item.restorable)
  const invalid = blocked || !reason.trim() || (typeChange && !target) ||
    (action === 'Restore' && !selected) || loading || historyError
  const date = (ms: number) => new Date(ms).toLocaleString()
  const config = preview?.conversion
  const resources = config && [
    config.attachment && t('admin.controls.attachment'), config.image && t('admin.controls.image'),
    config.checker && t('admin.controls.checker'), config.starter && t('admin.controls.starter'),
  ].filter(Boolean).join(', ')

  useEffect(() => {
    const aborter = new AbortController()
    setLoading(true)
    setHistoryError(false)
    setSnapshot(null)
    void api.edit.challengeControlHistory(gameId, challengeId, offset, { signal: aborter.signal })
      .then(response => {
        const data = assertJsonResponse(response)
        if (!validControlHistory(data)) throw new Error()
        if (!aborter.signal.aborted) setHistory(data)
      }).catch(() => { if (!aborter.signal.aborted) setHistoryError(true) })
      .finally(() => { if (!aborter.signal.aborted) setLoading(false) })
    return () => aborter.abort()
  }, [gameId, challengeId, offset, reload])

  useEffect(() => {
    if (preview) cancel.current?.focus()
  }, [preview])

  const send = async () => {
    if (guard.current || invalid || wait || (preview && preview.expiresAt <= getServerNowMilliseconds())) return
    guard.current = true
    setBusy(true)
    setError('')
    try {
      if (preview) {
        const result = assertJsonResponse(await api.edit.applyChallengeControl(gameId, challengeId, preview.previewId))
        if (result?.decisionId !== preview.previewId) throw new Error()
        showSuccessMsg(t('admin.controls.saved'))
        onSaved()
        close()
        return
      }
      let change: ChallengeControlAction
      if (action === 'ChangeType') {
        if (!target) return
        change = { action, targetType: target }
      } else if (action === 'Restore') {
        if (!selected) return
        change = { action, snapshotId: selected.id }
      } else change = { action }
      const result = assertJsonResponse(await api.edit.previewChallengeControl(gameId, challengeId, {
        expectedRevision: challenge.revision, reason: reason.trim(), change,
      }))
      if (!validControlPreview(result) || result.currentType !== challenge.type ||
          result.targetType !== (typeChange ? target : challenge.type)) throw new Error()
      setPreview(result)
    } catch (failure) {
      setError(tryGetErrorMsg(failure, t) || t('admin.controls.failed'))
      if (preview) {
        setPreview(undefined)
        setReload(n => n + 1)
      }
    } finally {
      setLastRequest(getServerNowMilliseconds())
      guard.current = false
      setBusy(false)
    }
  }

  return (
    <AccessibleModal opened returnFocus={false} onClose={() => { if (!guard.current) close() }} size="lg"
      closeOnEscape={!busy} closeOnClickOutside={!busy} withCloseButton={!busy}
      title={t('admin.controls.title')}>
      <Stack gap="sm" style={{ overflowWrap: 'anywhere' }}>
        <Text fw={600}>{preview?.gameTitle ?? `#${gameId}`} · {challenge.title}</Text>
        {error && <StatusAlert tone="error">{error}</StatusAlert>}
        {preview ? (
          <>
            <Text role="status" fw={600}>{t(labels[action])} · {reason}</Text>
            {selected && action === 'Restore' && <Text size="sm">{date(selected.decidedAt)} · {selected.reason}</Text>}
            {config ? (
              <StatusAlert tone="warning" title={`${typeName(preview.currentType)} → ${typeName(preview.targetType)}`}>
                {t('admin.controls.conversion', { flags: config.flagCount, resources: resources || t('admin.controls.none') })}
              </StatusAlert>
            ) : (
              <>
                <Text size="sm">{t('admin.controls.compare')}</Text>
                <Standings teams={preview.teams} />
              </>
            )}
            {expired && <StatusAlert tone="warning">{t('admin.bonus.expired')}</StatusAlert>}
          </>
        ) : (
          <>
            <Select label={t('admin.controls.action')} value={action} allowDeselect={false} disabled={busy}
              data={(Object.keys(labels) as Operation[]).map(value => ({ value, label: t(labels[value]) }))}
              onChange={value => { if (value && Object.hasOwn(labels, value)) setAction(value as Operation); setError('') }} />
            {blocked && <StatusAlert tone="warning">
              {t(typeChange ? 'admin.controls.disable' : 'admin.controls.enable')}
            </StatusAlert>}
            {typeChange ? (
              <Select label={t('admin.controls.target', { current: typeName(challenge.type) })}
                data={Object.values(ChallengeType).filter(kind => kind !== challenge.type)
                  .map(value => ({ value, label: typeName(value) }))}
                value={target} disabled={busy} onChange={value => setTarget(value as ChallengeType | null)} />
            ) : (
              <StatusAlert tone={action === 'Reset' ? 'warning' : 'info'}>
                {t(action === 'Reset' ? 'admin.controls.reset_help' : action === 'Restore' ?
                  'admin.controls.restore_help' : 'admin.controls.live_help')}
              </StatusAlert>
            )}
            {loading ? <LoadingState variant="inline" /> : historyError ? (
              <StatusAlert tone="error" action={<Button variant="default" onClick={() => setReload(n => n + 1)}>
                {t('common.button.retry', 'Retry')}</Button>}>{t('admin.controls.failed')}</StatusAlert>
            ) : (
              <>
                {active && <Text size="sm" fw={600}>{t('admin.controls.active')} · {t(labels[active.action])} · {date(active.decidedAt)}</Text>}
                {action === 'Restore' && (
                  <Select label={t('admin.controls.snapshot')} value={snapshot} onChange={setSnapshot}
                    disabled={busy} nothingFoundMessage={t('admin.controls.no_snapshot')}
                    data={history.filter(item => item.restorable).map(item => ({
                      value: item.id, label: `${date(item.decidedAt)} · ${t(labels[item.action])} · ${item.reason}`,
                    }))} />
                )}
                {(history.length > 0 || offset > 0) && (
                  <Stack gap={4}>
                    <Text size="sm" fw={600}>{t('admin.controls.history')}</Text>
                    <Stack gap={6} mah="18dvh" style={{ overflowY: 'auto' }} role="region"
                      tabIndex={0} aria-label={t('admin.controls.history')}>
                      {history.map(item => (
                        <Text size="sm" key={item.id}>
                          {date(item.decidedAt)} · {t(labels[item.action])} · {item.reason}
                          {item.previousType !== item.nextType &&
                            <Text span display="block">{typeName(item.previousType)} → {typeName(item.nextType)}</Text>}
                          <Text span size="xs" c="dimmed" display="block">{item.actorId}</Text>
                        </Text>
                      ))}
                    </Stack>
                    {(offset > 0 || history.length === 25) && (
                      <Group>
                        <Button size="xs" variant="default" disabled={busy || !offset} onClick={() => setOffset(offset - 25)}>
                          {t('admin.controls.newer')}</Button>
                        <Button size="xs" variant="default" disabled={busy || history.length < 25} onClick={() => setOffset(offset + 25)}>
                          {t('admin.controls.older')}</Button>
                      </Group>
                    )}
                  </Stack>
                )}
              </>
            )}
            <TextInput label={t('admin.controls.reason')} value={reason} required maxLength={512} disabled={busy}
              onChange={event => setReason(event.currentTarget.value)} />
          </>
        )}
        {wait > 0 && <Text role="timer" size="sm">{t('admin.bonus.wait', { wait })}</Text>}
        <Group justify="flex-end">
          <Button variant="default" ref={cancel} disabled={busy} onClick={close}>{t('common.button.cancel', 'Cancel')}</Button>
          {preview && <Button variant="subtle" disabled={busy} onClick={() => setPreview(undefined)}>
            {t('common.button.back', 'Back')}</Button>}
          <Button loading={busy} disabled={invalid || !!expired || wait > 0} onClick={() => void send()}
            color={preview ? (action === 'Reset' || typeChange ? ACTION_COLORS.destructive : ACTION_COLORS.positive) : undefined}>
            {preview ? t(labels[action]) : t('admin.controls.preview')}
          </Button>
        </Group>
      </Stack>
    </AccessibleModal>
  )
}

export function ChallengeControl(props: Props) {
  const { user } = useUser()
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const trigger = useRef<HTMLButtonElement>(null)
  const close = () => {
    setOpen(false)
    // The dialog unmounts immediately, before a modal exit transition can return focus.
    requestAnimationFrame(() => trigger.current?.focus({ preventScroll: true }))
  }
  if (user?.role !== Role.Admin && user?.role !== Role.SuperAdmin) return null
  return (
    <>
      <Button ref={trigger} variant="default" disabled={props.disabled} onClick={() => setOpen(true)}>
        {t('admin.controls.title')}
      </Button>
      {open && <ControlDialog {...props} close={close} />}
    </>
  )
}
