import { Button, Drawer, Group, Stack, Table, Text } from '@mantine/core'
import { mdiAccountCheckOutline, mdiAccountQuestionOutline, mdiIpNetwork, mdiMagnify, mdiPulse, mdiRefresh } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import api from '@Api'
import { Empty } from '@Components/Empty'
import { RequestError } from '@Components/RequestError'
import { LoadingState } from '@Components/ui/LoadingState'
import { Metric } from '@Components/ui/Metric'
import { SectionCard } from '@Components/ui/SectionCard'
import { TableViewport } from '@Components/ui/TableViewport'
import type { ActivitySource } from '@Utils/HoneypotActivity'
import { ActivityPages, HoneypotHistory, activityOptions } from './HoneypotHistory'
import classes from './HoneypotActivity.module.css'

export function HoneypotActivity() {
  const { t, i18n } = useTranslation()
  const [offset, setOffset] = useState(0)
  const [review, setReview] = useState<ActivitySource | null>(null)
  const { data, error, isValidating, mutate } = useSWR(
    `/api/admin/honeypot-activity?offset=${offset}`,
    () => api.admin.honeypotActivity(offset),
    activityOptions
  )
  const title = t('game.cheat_analysis.honeypot.title', 'Platform-wide hits · Last 24 hours')
  const hits = t('game.cheat_analysis.honeypot.hits', 'Estimated hits')
  const format = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'medium' })
  const number = new Intl.NumberFormat(i18n.language)

  return (
    <SectionCard
      title={title}
      order={3}
      description={t(
        'game.cheat_analysis.honeypot.scope',
        'Accounts appear only on verified activity. A network source can be shared. Sampled hits do not affect suspicion scores.'
      )}
      actions={
        !error && (
          <Button
            size="xs"
            variant="default"
            loading={isValidating}
            onClick={() => void mutate()}
            leftSection={<Icon path={mdiRefresh} size={0.7} aria-hidden />}
          >
            {t('common.button.refresh', 'Refresh')}
          </Button>
        )
      }
    >
      {error ? (
        <RequestError name={title} retrying={isValidating} onRetry={() => mutate()} />
      ) : !data ? (
        <LoadingState label={t('game.cheat_analysis.honeypot.loading', 'Loading honeypot activity…')} />
      ) : (
        <Stack gap="md">
          <div className={classes.overview} aria-live="polite">
            <Metric variant="card" icon={mdiPulse} label={hits} value={number.format(data.estimatedHits)} />
            <Metric variant="card" icon={mdiIpNetwork} label={t('game.cheat_analysis.honeypot.networks')} value={number.format(data.uniqueSources)} />
            <Metric variant="card" icon={mdiAccountCheckOutline} label={t('game.cheat_analysis.honeypot.accounts')} value={number.format(data.identifiedAccounts)} />
            <Metric variant="card" icon={mdiAccountQuestionOutline} label={t('game.cheat_analysis.honeypot.unknown_hits')} value={number.format(data.unattributedHits)} />
          </div>
          <Group justify="space-between" gap="xs">
            <Text fw={600}>{t('game.cheat_analysis.honeypot.activity')}</Text>
            <Text size="xs" c="var(--app-text-secondary)">
              {t('game.cheat_analysis.honeypot.updated', 'Updated {{time}}', { time: format.format(data.updatedAt) })}
            </Text>
          </Group>
          {!data.sources.length ? (
            <Empty title={t(offset ? 'game.cheat_analysis.honeypot.expired' : 'game.cheat_analysis.honeypot.empty')} />
          ) : (
            <div className={classes.results}>
              <TableViewport label={t('game.cheat_analysis.honeypot.activity')}>
                <Table className={classes.sources} verticalSpacing="sm" highlightOnHover>
                  <Table.Thead>
                    <Table.Tr>
                      {(['account', 'network', 'hits', 'last_seen', 'action'] as const).map((column) => (
                        <Table.Th key={column} scope="col">{t(`game.cheat_analysis.honeypot.${column}`)}</Table.Th>
                      ))}
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {data.sources.map((source) => {
                      const name = source.username || t('game.cheat_analysis.honeypot.unknown')
                      const label = source.sourceLabel
                        ? t('game.cheat_analysis.honeypot.source', { label: source.sourceLabel })
                        : t('game.cheat_analysis.honeypot.no_source')
                      const status = t(`game.cheat_analysis.honeypot.status.${source.attribution}`)
                      return (
                        <Table.Tr key={source.key}>
                          <Table.Td>
                            <Text size="sm" fw={600}><bdi>{name}</bdi></Text>
                            <Text size="xs" c="var(--app-text-secondary)">{status}</Text>
                          </Table.Td>
                          <Table.Td>
                            <Text size="sm" ff="monospace">{source.ipHint || t('game.cheat_analysis.honeypot.no_ip')}</Text>
                            <Text size="xs" c="var(--app-text-secondary)">{label}</Text>
                            {source.shared && <Text size="xs" fw={600}>{t('game.cheat_analysis.honeypot.shared')}</Text>}
                          </Table.Td>
                          <Table.Td>
                            <Text size="sm" fw={600} className={classes.numeric}>
                              <span className={classes.mobile}>{hits} · </span>{number.format(source.estimatedHits)}
                            </Text>
                          </Table.Td>
                          <Table.Td>
                            <Text size="sm"><span className={classes.mobile}>{t('game.cheat_analysis.honeypot.last_seen')} · </span>{format.format(source.lastSeen)}</Text>
                          </Table.Td>
                          <Table.Td>
                            <Button size="xs" variant="default" leftSection={<Icon path={mdiMagnify} size={0.7} aria-hidden />}
                              aria-label={`${t('game.cheat_analysis.honeypot.review')} · ${name} · ${status} · ${label}`}
                              onClick={() => setReview(source)}>
                              {t('game.cheat_analysis.honeypot.review')}
                            </Button>
                          </Table.Td>
                        </Table.Tr>
                      )
                    })}
                  </Table.Tbody>
                </Table>
              </TableViewport>
            </div>
          )}
          <ActivityPages offset={offset} change={setOffset} more={data.hasMore} />
          <Drawer
            position="right"
            opened={!!review}
            onClose={() => setReview(null)}
            title={t('game.cheat_analysis.honeypot.history')}
            closeButtonProps={{ 'aria-label': t('game.cheat_analysis.honeypot.close') }}
            size="lg"
          >
            {review && <HoneypotHistory key={review.key} source={review} />}
          </Drawer>
          {!!data.recent.length && (
            <details>
              <summary>{t('game.cheat_analysis.honeypot.totals')}</summary>
              <TableViewport label={title}>
                <Table captionSide="top" striped>
                  <Table.Caption>
                    {t('game.cheat_analysis.honeypot.caption', 'Showing {{shown}} of {{total}} active minutes · Newest first · Local time', {
                      shown: data.recent.length,
                      total: number.format(data.activeMinutes),
                    })}
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('game.cheat_analysis.honeypot.last', 'Last hit in minute')}</Table.Th>
                      <Table.Th scope="col" ta="right">{hits}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {data.recent.map((minute) => (
                      <Table.Tr key={minute.lastHitAt}>
                        <Table.Td>{format.format(minute.lastHitAt)}</Table.Td>
                        <Table.Td ta="right">{number.format(minute.estimatedHits)}</Table.Td>
                      </Table.Tr>
                    ))}
                  </Table.Tbody>
                </Table>
              </TableViewport>
            </details>
          )}
        </Stack>
      )}
    </SectionCard>
  )
}
