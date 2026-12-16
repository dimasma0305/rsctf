import { Button, Group, Paper, Stack, Text } from '@mantine/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import api from '@Api'
import { Empty } from '@Components/Empty'
import { RequestError } from '@Components/RequestError'
import { LoadingState } from '@Components/ui/LoadingState'
import { activityPageSize, reportedClient, type ActivitySource } from '@Utils/HoneypotActivity'
import classes from './HoneypotActivity.module.css'

export const activityOptions = {
  revalidateOnFocus: false,
  revalidateOnReconnect: false,
  shouldRetryOnError: false,
  keepPreviousData: false,
}

export function ActivityPages({ offset, more, change }: {
  offset: number
  more: boolean
  change: (offset: number) => void
}) {
  const { t } = useTranslation()
  if (!offset && !more) return null
  return (
    <Group justify="space-between">
      <Button size="xs" variant="default" disabled={!offset} onClick={() => change(offset - activityPageSize)}>
        {t('game.cheat_analysis.honeypot.previous')}
      </Button>
      <Text size="sm" aria-live="polite">
        {t('game.cheat_analysis.honeypot.page', { number: 1 + offset / activityPageSize })}
      </Text>
      <Button size="xs" variant="default" disabled={!more} onClick={() => change(offset + activityPageSize)}>
        {t('game.cheat_analysis.honeypot.next')}
      </Button>
    </Group>
  )
}

export function ObservationTimes({ first, last }: { first: number, last: number }) {
  const { t, i18n } = useTranslation()
  const format = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'medium' })
  return (
    <Group gap="md">
      {(['first_seen', 'last_seen'] as const).map((field) => (
        <Stack key={field} gap={0}>
          <Text size="xs" c="var(--app-text-secondary)">{t(`game.cheat_analysis.honeypot.${field}`)}</Text>
          <Text size="sm">{format.format(field === 'first_seen' ? first : last)}</Text>
        </Stack>
      ))}
    </Group>
  )
}

export function HoneypotHistory({ source }: { source: ActivitySource }) {
  const { t, i18n } = useTranslation()
  const [offset, setOffset] = useState(0)
  const { data, error, isValidating, mutate } = useSWR(
    `/api/admin/honeypot-activity?source=${source.key}&offset=${offset}`,
    () => api.admin.honeypotHistory(source.key, offset),
    activityOptions
  )
  const title = t('game.cheat_analysis.honeypot.history')
  if (error) return <RequestError name={title} retrying={isValidating} onRetry={() => mutate()} />
  if (!data) return <LoadingState label={t('game.cheat_analysis.honeypot.loading')} />
  return (
    <Stack gap="md" className={classes.history}>
      <Stack gap="xs">
        <Text size="lg" fw={700}><bdi>{data.history[0]?.username || t('game.cheat_analysis.honeypot.unknown')}</bdi></Text>
        <Text fw={600} size="sm">{t(`game.cheat_analysis.honeypot.status.${source.attribution}`)}</Text>
        {source.sessionOwner && (
          <Text size="sm">{t('game.cheat_analysis.honeypot.owner')} · <bdi>{source.sessionOwner}</bdi></Text>
        )}
        <Text size="sm" c="var(--app-text-secondary)">{t(`game.cheat_analysis.honeypot.reason.${source.attribution}`)}</Text>
        {!!source.teams.length && (
          <Text size="sm">{t('game.cheat_analysis.honeypot.teams')} · <bdi>{source.teams.join(', ')}</bdi></Text>
        )}
      </Stack>
      <Paper withBorder radius="md" p="sm">
        <Stack gap="xs">
          <Text fw={600} size="sm">
            {source.ipHint || t('game.cheat_analysis.honeypot.no_ip')} · {source.sourceLabel
              ? t('game.cheat_analysis.honeypot.source', { label: source.sourceLabel })
              : t('game.cheat_analysis.honeypot.no_source')}
          </Text>
          {source.shared && <Text size="sm">{t('game.cheat_analysis.honeypot.shared')}</Text>}
          <ObservationTimes first={source.firstSeen} last={source.lastSeen} />
          <Text size="sm">{t('game.cheat_analysis.honeypot.frequency', { hits: source.estimatedHits, minutes: source.activeMinutes })}</Text>
        </Stack>
      </Paper>
      <Text size="sm">{t('game.cheat_analysis.honeypot.grouping')}</Text>
      {!data.history.length && <Empty title={t('game.cheat_analysis.honeypot.expired')} />}
      {data.history.map((entry) => (
        <Paper key={entry.id} withBorder radius="md" p="sm">
          <Stack gap="xs">
            <Group justify="space-between">
              <Text fw={600}>{t(`game.cheat_analysis.honeypot.categories.${entry.category}`)}</Text>
              <Text size="sm">{t('game.cheat_analysis.honeypot.hits')} · {entry.estimatedHits.toLocaleString(i18n.language)}</Text>
            </Group>
            <ObservationTimes first={entry.firstSeen} last={entry.lastSeen} />
            {entry.userAgent ? (
              <details>
                <summary>{reportedClient(entry.userAgent) || t('game.cheat_analysis.honeypot.agent')}</summary>
                <Text size="xs" c="var(--app-text-secondary)" mt="xs"><bdi>{entry.userAgent}</bdi></Text>
              </details>
            ) : (
              <Text size="xs">{t('game.cheat_analysis.honeypot.agent')} · <span>{t('game.cheat_analysis.honeypot.unavailable')}</span></Text>
            )}
          </Stack>
        </Paper>
      ))}
      <ActivityPages offset={offset} more={data.hasMore} change={setOffset} />
    </Stack>
  )
}
