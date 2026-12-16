import { Badge, Button, Group, Modal, Paper, Skeleton, Stack, Text } from '@mantine/core'
import { mdiHistory } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import api, { type ControlJobStatus } from '@Api'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { CompletionPollSWRConfig, jitterPollingDelay, useCompletionPolling } from '@Hooks/useCompletionPolling'
import { isRetryableHttpError } from '@Utils/HttpError'
import type { ResetPage } from '@Utils/AdResetHistory'

const colors: Record<ControlJobStatus, string> = {
  Queued: 'gray', Running: 'blue', Succeeded: 'teal', Failed: 'red', Cancelled: 'orange',
}
const size = 50

function History({ gameId, pending }: { gameId: number; pending: number }) {
  const { t, i18n } = useTranslation()
  const [skip, setSkip] = useState(0)
  const [search, setSearch] = useState('')
  const key = `/api/edit/games/${gameId}/ad/ResetJobs?skip=${skip}&count=${size}`
  const { data, error, isValidating, mutate } = useSWR<ResetPage>(
    key,
    () => api.edit.editAdResetJobs(gameId, skip, size),
    { ...CompletionPollSWRConfig, revalidateOnMount: true, dedupingInterval: 0 }
  )
  useCompletionPolling({
    key, phase: String(pending), enabled: true, data, error, isValidating, mutate,
    successDelay: page => jitterPollingDelay(pending || page.jobs.some(j => !j.finishedAtUtc) ? 2000 : 10000),
  })
  const page = error && !isRetryableHttpError(error) ? undefined : data
  const needle = search.trim().toLowerCase()
  const jobs = page?.jobs.filter(job =>
    [job.team, job.challenge, job.id].some(field => field?.toLowerCase().includes(needle))
  )
  const date = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'medium' })
  return (
    <Stack gap="sm">
      <SearchInput label={t('admin.reset_jobs.search')} value={search} onChange={setSearch} />
      {error && (
        <StatusAlert
          tone={page ? 'warning' : 'error'}
          title={t('admin.reset_jobs.error')}
          action={<Button variant="default" loading={isValidating} onClick={() => void mutate()}>
            {t('admin.button.ad_ops.retry', 'Retry')}
          </Button>}
        />
      )}
      {!page && !error && (
        <Stack role="status" aria-label={t('admin.reset_jobs.title')}>
          {[1, 2, 3].map(i => <Skeleton key={i} height={96} animate={false} />)}
        </Stack>
      )}
      {page && jobs && (
        <>
          {jobs.length === 0 && (
            <StatusAlert tone="neutral" iconPath={mdiHistory}>
              {t(needle ? 'admin.reset_jobs.no_match' : 'admin.reset_jobs.empty')}
            </StatusAlert>
          )}
          <Stack gap="xs" role="list" aria-label={t('admin.reset_jobs.title')}>
            {jobs.map(job => (
              <Paper key={job.id} role="listitem" withBorder p="sm" radius="md">
                <Group justify="space-between" gap="xs">
                  <Text fw={600} size="sm" style={{ overflowWrap: 'anywhere' }}>
                    {job.team ?? '—'} · {job.challenge ?? '—'}
                  </Text>
                  <Badge color={colors[job.status]} variant="light" role="status">
                    {t(`admin.reset_jobs.${job.status}`)}
                  </Badge>
                </Group>
                <Text size="xs" c="dimmed" mt="xs">
                  {t('admin.reset_jobs.requested', { time: date.format(job.createdAtUtc) })}
                </Text>
                {job.finishedAtUtc !== null && (
                  <Text size="xs">{t('admin.reset_jobs.finished', { time: date.format(job.finishedAtUtc) })}</Text>
                )}
                <Text size="xs" c="dimmed" ff="monospace" style={{ overflowWrap: 'anywhere' }}>{job.id}</Text>
              </Paper>
            ))}
          </Stack>
          {(skip > 0 || page.hasMore) && (
            <Group justify="space-between">
              <Button variant="default" disabled={!skip} onClick={() => setSkip(skip - size)}>
                {t('admin.reset_jobs.newer')}
              </Button>
              <Button variant="default" disabled={!page.hasMore} onClick={() => setSkip(skip + size)}>
                {t('admin.reset_jobs.older')}
              </Button>
            </Group>
          )}
        </>
      )}
    </Stack>
  )
}

export function AdResetHistory({ gameId, pending }: { gameId: number; pending: number }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="default" leftSection={<Icon path={mdiHistory} size={0.9} />} onClick={() => setOpen(true)}>
        {t('admin.reset_jobs.title')}{pending > 0 && ` (${pending})`}
      </Button>
      <Modal
        opened={open}
        onClose={() => setOpen(false)}
        title={t('admin.reset_jobs.title')}
        closeButtonProps={{ 'aria-label': t('common.button.close', 'Close') }}
        size="lg"
      >
        {open && <History key={gameId} gameId={gameId} pending={pending} />}
      </Modal>
    </>
  )
}
