import { Badge, Button, Group, Paper, Stack, Text } from '@mantine/core'
import { useCallback, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal } from '@Components/AccessibleModal'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { statusMeta } from '@Utils/AdOpsPresentation'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import api, { type AdServiceHistory, type AdServiceScope } from '@Api'
import { AdSlaDecision } from './AdSlaDecision'

interface Props extends AdServiceScope {
  label: string
  onClose: () => void
}

export function AdServiceHistoryDialog({ label, onClose, ...scope }: Props) {
  const { gameId, service } = scope
  const { t, i18n } = useTranslation()
  const [before, setBefore] = useState<number>()
  const [opened, setOpened] = useState(true)
  const [review, setReview] = useState<number>()
  const trigger = useRef<HTMLButtonElement | null>(null)
  const request = useCallback(
    (signal: AbortSignal) => api.edit.editAdServiceHistory(gameId, service, before, { signal }),
    [gameId, service, before]
  )
  const { data, error, isValidating, mutate } = useChallengePolling<AdServiceHistory>({
    key: `/api/edit/games/${gameId}/ad/Services/${service}/History:${before ?? 'latest'}`,
    active: opened,
    refreshInterval: 0,
    request,
  })
  const page = error ? undefined : data
  const activeReview = page?.rounds.find(round => round.number === review && round.canReviewSla)
  const finishReview = (refresh: boolean) => {
    setReview(undefined)
    if (refresh) void mutate().catch(() => undefined)
    requestAnimationFrame(() => trigger.current?.focus())
  }
  const changePage = (cursor?: number) => {
    setReview(undefined)
    setBefore(cursor)
  }
  const date = new Intl.DateTimeFormat(i18n.language, { dateStyle: 'medium', timeStyle: 'medium' })
  return (
    <AccessibleModal
      opened={opened}
      returnFocus={false}
      onClose={() => setOpened(false)}
      onExitTransitionEnd={onClose}
      title={t('admin.service_history.title')}
      size="lg"
    >
      <Stack gap="sm">
        <Text fw={600} style={{ overflowWrap: 'anywhere' }}>{label}</Text>
        <Group gap="xs">
          <Button variant="default" size="xs" loading={isValidating} disabled={!!activeReview} onClick={() => void mutate().catch(() => undefined)}>
            {t('admin.service_history.refresh')}
          </Button>
          {before !== undefined && (
            <Button variant="default" size="xs" disabled={!!activeReview} onClick={() => changePage()}>
              {t('admin.service_history.latest')}
            </Button>
          )}
          {page?.beforeRound != null && (
            <Button variant="default" size="xs" disabled={!!activeReview} onClick={() => changePage(page.beforeRound ?? undefined)}>
              {t('admin.reset_jobs.older')}
            </Button>
          )}
        </Group>
        {error && <StatusAlert tone="error">{t('admin.service_history.failed')}</StatusAlert>}
        {!page && !error && <LoadingState label={t('common.content.loading')} />}
        {page?.rounds.length === 0 && <StatusAlert tone="neutral">{t('admin.service_history.empty')}</StatusAlert>}
        {page && (
          <Stack role="list" aria-label={t('admin.service_history.title')} gap="xs">
            {page.rounds.map(round => (
              <Paper withBorder p="sm" radius="md" role="listitem" key={round.number}>
                <Stack gap={4}>
                  <Group gap="xs">
                    <Text fw={600} size="sm">{t('admin.service_history.round', { number: round.number })}</Text>
                    <Badge variant="light" color={statusMeta(round.verdict).color}>
                      {t(`admin.service_history.verdict.${round.verdict}`)}
                    </Badge>
                    {round.excluded && <Text size="sm">{t('admin.reset_jobs.exempt')}</Text>}
                  </Group>
                  <Text size="xs" c="dimmed">
                    {round.checkedAt == null
                      ? t('admin.service_history.started', { time: date.format(round.startedAt) })
                      : t('admin.service_history.checked', { time: date.format(round.checkedAt) })}
                  </Text>
                  {round.reason && <Text size="sm">{t(`admin.service_history.reason.${round.reason}`)}</Text>}
                  {round.changes.map((change, index) => (
                    <Stack gap={2} mt={4} key={`${change.requestedAt}-${index}`}>
                      <Text size="sm" fw={500}>
                        {t(`admin.service_history.${change.kind}`)} · {t(`admin.reset_jobs.${change.status}`)}
                      </Text>
                      <Text size="xs" c="dimmed">
                        {t('admin.reset_jobs.requested', { time: date.format(change.requestedAt) })}
                        {change.finishedAt != null && (
                          <> · {t('admin.reset_jobs.finished', { time: date.format(change.finishedAt) })}</>
                        )}
                      </Text>
                    </Stack>
                  ))}
                  {round.changesTruncated && <Text size="xs">{t('admin.service_history.truncated')}</Text>}
                  {round.exclusionReason && <Text size="sm">{t(`admin.sla.${round.exclusionReason}`)}</Text>}
                  {round.canReviewSla && (
                    <Group gap="xs">
                      <Button
                        size="xs"
                        variant="default"
                        aria-expanded={review === round.number}
                        disabled={!!activeReview}
                        onClick={event => {
                          trigger.current = event.currentTarget
                          setReview(round.number)
                        }}
                      >
                        {t(round.excluded ? 'admin.sla.review_restore' : 'admin.sla.review', { number: round.number })}
                      </Button>
                    </Group>
                  )}
                  {round.canReviewSla && review === round.number && (
                    <AdSlaDecision
                      key={`${round.verdict}:${round.checkedAt}:${round.exclusionReason}`}
                      scope={scope}
                      round={round}
                      onFinish={finishReview}
                    />
                  )}
                </Stack>
              </Paper>
            ))}
          </Stack>
        )}
      </Stack>
    </AccessibleModal>
  )
}
