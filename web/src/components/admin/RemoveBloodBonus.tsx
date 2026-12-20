import { Button, Group, Paper, Stack, Text } from '@mantine/core'
import { memo, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { SubmissionType } from '@Api'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { type BloodPreview, bonusExpired, bonusWait, confirmRemoval, previewRemoval } from '@Utils/BloodPreview'
import { httpErrorStatus } from '@Utils/HttpError'
import { getServerNowMilliseconds, useServerNow } from '@Utils/ServerClock'
import { BloodBonus, showErrorMsg, showSuccessMsg } from '@Utils/Shared'

interface Props {
  gameId: number
  onSaved: () => void
  onRecheck: () => void
  setPending: (pending: boolean) => void
}

// A clock tick must not redraw hundreds of rows while the operator reads them.
const StandingChanges = memo(function StandingChanges({ teams }: Pick<BloodPreview, 'teams'>) {
  const { t } = useTranslation()
  const rank = (value: number) => value ? `#${value}` : t('admin.bonus.unranked')
  if (!teams.length) return <StatusAlert tone="info">{t('admin.bonus.empty')}</StatusAlert>
  return (
    <Stack gap="xs" role="region" tabIndex={0} aria-label={t('admin.bonus.standings')}
      mah="40dvh" style={{ overflowY: 'auto', overflowWrap: 'anywhere' }}>
      {teams.map(row => (
        <Paper key={row.teamId} p="sm" withBorder>
          <Group justify="space-between" gap="xs">
            <Text fw={600}>{row.name}</Text>
            <Text size="sm">{rank(row.rank)} → {rank(row.newRank)}</Text>
          </Group>
          <Text size="sm">
            {t('admin.bonus.overall', { before: row.overall.toFixed(4), after: row.newOverall.toFixed(4) })}
          </Text>
          <Text size="sm">{t('admin.bonus.points', { before: row.points, after: row.newPoints })}</Text>
        </Paper>
      ))}
    </Stack>
  )
})

export function RemoveBloodBonus({ gameId, onSaved, onRecheck, setPending }: Props) {
  const { t } = useTranslation()
  const [preview, setPreview] = useState<BloodPreview>()
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState(false)
  const [lastResponse, setLastResponse] = useState<number | null>(null)
  const now = useServerNow().valueOf()
  const wait = bonusWait(lastResponse, now)
  const expired = preview && bonusExpired(preview, now)
  const guard = useRef(false)
  const summary = useRef<HTMLParagraphElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const restoreFocus = useRef(false)

  useEffect(() => {
    // Expiry removes the focused summary, table or action. Leave focus alone
    // if the operator already navigated to the dialog's close control.
    if (restoreFocus.current || (expired && document.activeElement === document.body)) trigger.current?.focus()
    else if (!expired && (preview || failed)) summary.current?.focus()
    restoreFocus.current = false
  }, [preview, failed, expired])

  const update = async (confirmation?: BloodPreview) => {
    if (guard.current || wait > 0) return
    // Focus or a background tab can outlive the most recent clock tick.
    if (confirmation && bonusExpired(confirmation, getServerNowMilliseconds())) return
    guard.current = true
    setPending(true)
    setBusy(true)
    setFailed(false)
    try {
      if (confirmation) {
        await confirmRemoval(gameId, confirmation.previewId)
        showSuccessMsg(t('admin.bonus.saved'))
        onSaved()
      } else {
        setPreview(await previewRemoval(gameId))
      }
    } catch (error) {
      if (httpErrorStatus(error) !== 429) {
        setFailed(true)
        setPreview(undefined)
        // A lost confirmation may already have committed. Read back without replaying it.
        if (confirmation) onRecheck()
      }
      showErrorMsg(error, t)
    } finally {
      setLastResponse(getServerNowMilliseconds())
      guard.current = false
      setBusy(false)
      setPending(false)
    }
  }

  const rates = new BloodBonus(preview?.bloodBonus)
  const current = [SubmissionType.FirstBlood, SubmissionType.SecondBlood, SubmissionType.ThirdBlood]
    .map(tier => `${rates.getBonusNum(tier) / 10}%`).join(' / ')

  return (
    <Stack gap="sm">
      <StatusAlert tone="warning">{t('admin.bonus.warning')}</StatusAlert>
      {failed && <Text ref={summary} tabIndex={-1} role="alert" size="sm">{t('admin.bonus.retry')}</Text>}
      {preview && !expired ? (
        <>
          <Text ref={summary} tabIndex={-1} fw={600} role="status">{t('admin.bonus.rates', { current })}</Text>
          <Text size="sm">{t('admin.bonus.explain')}</Text>
          <StandingChanges teams={preview.teams} />
          <Button color="red" disabled={wait > 0} loading={busy} onClick={() => void update(preview)}>
            {t('admin.bonus.apply')}
          </Button>
          <Button variant="subtle" disabled={busy} onClick={() => {
            restoreFocus.current = true
            setPreview(undefined)
          }}>{t('common.button.back', 'Back')}</Button>
        </>
      ) : (
        <>
          {expired && <StatusAlert tone="info">{t('admin.bonus.expired')}</StatusAlert>}
          <Button ref={trigger} data-autofocus loading={busy} aria-disabled={wait > 0} data-disabled={wait > 0 || undefined}
            onClick={() => void update()}>
            {t('admin.bonus.preview')}
          </Button>
        </>
      )}
      {wait > 0 && <Text role="timer" size="sm">{t('admin.bonus.wait', { wait })}</Text>}
    </Stack>
  )
}
