import { Button, Group, Paper, Stack, Text } from '@mantine/core'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { SubmissionType } from '@Api'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { type BloodPreview, bonusWait, confirmRemoval, previewRemoval } from '@Utils/BloodPreview'
import { getServerNowMilliseconds, useServerNow } from '@Utils/ServerClock'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { BloodBonus, showErrorMsg, showSuccessMsg } from '@Utils/Shared'

interface Props {
  gameId: number
  onSaved: () => void
  setPending: (pending: boolean) => void
}

export function RemoveBloodBonus({ gameId, onSaved, setPending }: Props) {
  const { t } = useTranslation()
  const [preview, setPreview] = useState<BloodPreview>()
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState(false)
  const [lastResponse, setLastResponse] = useState<number | null>(null)
  const wait = bonusWait(lastResponse, useServerNow().valueOf())
  const guard = useRef(false)
  const update = async (confirmation?: BloodPreview) => {
    if (guard.current || wait > 0) return
    guard.current = true
    setPending(true)
    setBusy(true)
    setFailed(false)
    try {
      if (confirmation) {
        await confirmRemoval(gameId, confirmation.previewId)
        showSuccessMsg(t('admin.bonus.saved', 'All three bonuses are now 0%.'))
        onSaved()
      } else {
        setPreview(await previewRemoval(gameId))
      }
    } catch (error) {
      if (httpErrorStatus(error) !== 429) {
        setFailed(true)
        setPreview(undefined)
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
  return <Stack gap="sm">
    <StatusAlert tone="warning">
      {t('admin.bonus.warning', 'Removing bonuses recalculates past and future Jeopardy solves. Teams keep their solve badges. Other scoring rules stay locked.')}
    </StatusAlert>
    {failed && <Text role="alert" size="sm">{t('admin.bonus.retry', 'Check the current settings and preview again before applying.')}</Text>}
    {preview ? <>
      <Text fw={600} role="status">{t('admin.bonus.rates', 'First / second / third: {{current}} → 0% / 0% / 0%', { current })}</Text>
      <Text size="sm">{t('admin.bonus.explain', 'Overall rank, overall score and Jeopardy points before and after removal. Preview expires in two minutes or when standings change.')}</Text>
      {preview.teams.length === 0 && <StatusAlert tone="info">{t('admin.bonus.empty', 'No teams on the scoreboard yet.')}</StatusAlert>}
      {preview.teams.map(row => <Paper key={row.teamId} p="sm" withBorder>
        <Group justify="space-between" gap="xs">
          <Text fw={600} style={{ overflowWrap: 'anywhere' }}>{row.name}</Text>
          <Text size="sm">#{row.rank} → #{row.newRank}</Text>
        </Group>
        <Text size="sm">{t('admin.bonus.overall', 'Overall {{before}} → {{after}}', { before: row.overall.toFixed(4), after: row.newOverall.toFixed(4) })}</Text>
        <Text size="sm">{t('admin.bonus.points', 'Jeopardy {{before}} → {{after}}', { before: row.points, after: row.newPoints })}</Text>
      </Paper>)}
      <Button color="red" disabled={wait > 0} loading={busy} onClick={() => void update(preview)}>{t('admin.bonus.apply', 'Set all three bonuses to 0%')}</Button>
      <Button variant="subtle" disabled={busy} onClick={() => setPreview(undefined)}>{t('common.button.back', 'Back')}</Button>
    </> : <Button loading={busy} disabled={wait > 0} onClick={() => void update()}>{t('admin.bonus.preview', 'Preview bonus removal')}</Button>}
    {wait > 0 && <Text role="timer" size="sm">{t('admin.bonus.wait', 'Available in {{wait}}s', { wait })}</Text>}
  </Stack>
}
