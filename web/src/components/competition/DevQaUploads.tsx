import { Button, Group, Progress, Stack, Text } from '@mantine/core'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal } from '@Components/AccessibleModal'
import { SearchInput } from '@Components/ui/SearchInput'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'
import api from '@Api'
import { useChallengeChildDialog } from './ByocSourceHistory'

const teams = Array.from({ length: 10 }, (_, index) => 'ZIP QA ' + String(index + 1).padStart(2, '0'))

export function DevQaUploads({ gameId, challengeId }: { gameId: number; challengeId: number }) {
  const { t } = useTranslation()
  const { opened, trigger, open, close } = useChallengeChildDialog()
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState(0)
  const [search, setSearch] = useState('')
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])
  const run = async () => {
    if (pending.current) return
    const controller = new AbortController()
    pending.current = controller
    setBusy(true)
    try {
      const { signal } = controller
      const { makePlaytestZip } = await import('./AdPlaytestPatch')
      const starter = await api.game.downloadAdPatchStarter(gameId, challengeId, { signal })
      for (let i = done; i < 100; i++) {
        signal.throwIfAborted()
        const slot = Math.floor(i / 10)
        const revision = i % 10 + 1
        const zip = await makePlaytestZip(starter.data, challengeId, undefined, `${teams[slot]} revision ${revision}\n`)
        await api.game.saveDevQaZip(gameId, challengeId, slot + 1, revision, zip, signal)
        setDone(i + 1)
        // Keep this admin task below one request per second.
        if (i < 99) await new Promise(resolve => window.setTimeout(resolve, 1100))
      }
      showSuccessMsg(t('game.ad.patch.qa_done', '100 private QA ZIPs verified.'))
    } catch (cause) {
      if (!controller.signal.aborted) showErrorMsg(cause, t)
    } finally {
      pending.current = null
      setBusy(false)
    }
  }
  const title = t('game.ad.patch.qa_title', 'Dev admin · QA ZIP uploads')
  const matches = teams.filter(team => team.toLowerCase().includes(search.trim().toLowerCase()))
  return (
    <>
      <Button ref={trigger} variant="default" aria-haspopup="dialog" onClick={open}>{title}</Button>
      {opened && <AccessibleModal opened onClose={close} returnFocus={false} title={title}>
        <Stack gap="sm">
          <Text size="sm">{t('game.ad.patch.qa_hint', 'Save 10 private Field Notes ZIPs per QA team. Repeat runs verify existing revisions. This does not unlock, build or deploy services.')}</Text>
          <Progress value={done} aria-label={title} />
          <Text size="sm" role="status">{done} / 100</Text>
          <Group>
            <Button loading={busy} disabled={done === 100} onClick={() => void run()}>
              {done ? t('game.ad.patch.qa_resume', 'Resume uploads') : t('game.ad.patch.qa_start', 'Upload 100 test ZIPs')}
            </Button>
            {busy && <Button variant="default" onClick={() => pending.current?.abort()}>{t('game.ad.patch.qa_stop', 'Stop')}</Button>}
          </Group>
          <SearchInput visibleLabel value={search} onChange={setSearch} label={t('game.ad.patch.qa_find', 'Find a QA team')} />
          {matches.map(team => (
            <Group key={team} justify="space-between">
              <Text size="sm">{team}</Text>
              <Text size="sm">{Math.max(0, Math.min(10, done - teams.indexOf(team) * 10))} / 10</Text>
            </Group>
          ))}
          {!matches.length && <Text size="sm" role="status">{t('game.ad.patch.qa_empty', 'No matching QA teams.')}</Text>}
        </Stack>
      </AccessibleModal>}
    </>
  )
}
