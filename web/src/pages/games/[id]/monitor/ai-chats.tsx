import {
  ActionIcon,
  Badge,
  Button,
  Card,
  Group,
  Input,
  SegmentedControl,
  Stack,
  Text,
  Title,
  Tooltip,
} from '@mantine/core'
import { useClipboard } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import { mdiAlertOutline, mdiCheck, mdiContentCopy, mdiHistory, mdiOpenInNew, mdiRobotOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { WithGameMonitor } from '@Components/WithGameMonitor'
import { AiChatHistoryModal, aiChatDelayLabel } from '@Components/monitor/AiChatHistoryModal'
import { RecordFilters, RecordHeading, RecordResults } from '@Components/monitor/MonitorRecords'
import classes from '@Components/monitor/MonitorRecords.module.css'
import { STATUS_TONES } from '@Components/ui/StatusAlert'
import { aiChatHostname, safeAiChatHref } from '@Utils/AiChatLinks'
import { useLanguage } from '@Utils/I18n'
import api, { AiChatLinkRecord, AiChatLinkStatus } from '@Api'

const ITEM_COUNT_PER_PAGE = 50

const AiChats: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const clipboard = useClipboard({ timeout: 1500 })

  const [activePage, setPage] = useState(1)
  const [challengeFilter, setChallengeFilter] = useState<string | null>(null)
  const challengeId = challengeFilter ? Number(challengeFilter) : undefined
  const [statusFilter, setStatusFilter] = useState<AiChatLinkStatus | 'All'>('All')
  const status = statusFilter === 'All' ? undefined : statusFilter
  const [historyRecord, setHistoryRecord] = useState<AiChatLinkRecord | null>(null)

  const { data, error, isLoading, mutate } = api.game.useGameListAiChatLinks(
    numId,
    { count: ITEM_COUNT_PER_PAGE, skip: (activePage - 1) * ITEM_COUNT_PER_PAGE, challengeId, status },
    { refreshInterval: 0, revalidateOnFocus: false, keepPreviousData: false },
    numId > 0
  )
  const filtered = Boolean(challengeFilter || status)

  const total = data?.total ?? 0
  const totalPages = Math.max(1, Math.ceil(total / ITEM_COUNT_PER_PAGE))

  const onCopy = (url: string) => {
    clipboard.copy(url)
    showNotification({
      color: STATUS_TONES.success.color,
      message: t('game.ai_chat.copied', 'Link copied'),
      icon: <Icon path={mdiCheck} size={1} />,
    })
  }

  const formatTime = (time: number) => dayjs(time).locale(locale).format('SL LTS')

  const statusBadge = (record: AiChatLinkRecord) =>
    record.status === 'Missing' ? (
      <Badge
        size="sm"
        variant="light"
        color={STATUS_TONES.warning.color}
        tt="none"
        leftSection={<Icon path={mdiAlertOutline} size={0.55} aria-hidden="true" />}
      >
        {t('game.ai_chat.status.missing', 'Missing')}
      </Badge>
    ) : record.status === 'NoAi' ? (
      <Badge size="sm" variant="light" color={STATUS_TONES.neutral.color} tt="none">
        {t('game.ai_chat.status.no_ai', 'No AI used')}
      </Badge>
    ) : (
      <Badge size="sm" variant="light" color={STATUS_TONES.success.color} tt="none">
        {t('game.ai_chat.status.links', 'Links')}
      </Badge>
    )

  const recordCard = (record: AiChatLinkRecord) => (
    <Card
      key={`${record.participationId}:${record.challengeId}`}
      withBorder
      p="md"
      component="li"
      className={classes.record}
      data-ai-chat-record={record.status}
    >
      <Stack gap="sm">
        <Group gap="xs" align="flex-start" justify="space-between">
          <RecordHeading record={record} teamLabel={t('game.ai_chat.team', 'Team')} />
          {statusBadge(record)}
          {record.eventCount > 0 && (
            <Button
              size="xs"
              variant="default"
              leftSection={<Icon path={mdiHistory} size={0.6} aria-hidden="true" />}
              aria-label={t('game.ai_chat.history.open', 'History: {{team}} · {{challenge}}', {
                team: record.teamName,
                challenge: record.challengeTitle,
              })}
              aria-haspopup="dialog"
              onClick={() => setHistoryRecord(record)}
            >
              {t('game.ai_chat.history.button', 'History')}
            </Button>
          )}
        </Group>
        <div className={classes.metadata}>
          {record.solvedAt !== null && (
            <span>{t('game.ai_chat.solved_at', 'Solved {{time}}', { time: formatTime(record.solvedAt) })}</span>
          )}
          {record.firstDisclosedAt !== null && (
            <span>
              {t('game.ai_chat.first_disclosed_at', 'first disclosed {{time}}', {
                time: formatTime(record.firstDisclosedAt),
              })}
            </span>
          )}
          {record.delaySeconds !== null && <span>{aiChatDelayLabel(t, record.delaySeconds)}</span>}
          {record.editCount > 0 && (
            <span>{t('game.ai_chat.edit_count', 'edited {{count}}×', { count: record.editCount })}</span>
          )}
          {record.submittedBy && (
            <span>{t('game.ai_chat.submitted_by', 'Saved by {{user}}', { user: record.submittedBy })}</span>
          )}
          {record.updatedAt !== null && (
            <time dateTime={new Date(record.updatedAt).toISOString()}>{formatTime(record.updatedAt)}</time>
          )}
          {record.status === 'Missing' && (
            <strong className={classes.warning}>{t('game.ai_chat.no_disclosure', 'No disclosure')}</strong>
          )}
          {record.status === 'NoAi' && <strong>{t('game.ai_chat.declared_no_ai', 'Declared: no AI used')}</strong>}
        </div>
        {record.links.length > 0 && (
          <ul className={classes.entries}>
            {record.links.map((link) => {
              const href = safeAiChatHref(link.url)
              return (
                <li key={link.url} className={classes.entry}>
                  <Stack gap={4} miw={0}>
                    <Group gap={6}>
                      <Badge size="sm" variant="light" tt="none">
                        {link.providerLabel}
                      </Badge>
                      {!link.providerActive && (
                        <Badge size="sm" variant="light" color={STATUS_TONES.warning.color} tt="none">
                          {t('game.ai_chat.provider_blocked', 'Provider now blocked')}
                        </Badge>
                      )}
                      <Text size="sm" fw={600}>
                        {aiChatHostname(link.url)}
                      </Text>
                    </Group>
                    <Text size="xs" ff="monospace" className={classes.literal}>
                      {link.url}
                    </Text>
                  </Stack>
                  <Group gap={4} wrap="nowrap">
                    <Tooltip label={t('game.ai_chat.copy', 'Copy link')}>
                      <ActionIcon aria-label={t('game.ai_chat.copy', 'Copy link')} onClick={() => onCopy(link.url)}>
                        <Icon path={mdiContentCopy} size={0.75} aria-hidden="true" />
                      </ActionIcon>
                    </Tooltip>
                    {href && (
                      <Tooltip label={t('game.ai_chat.open', 'Open link in a new tab')}>
                        <ActionIcon
                          component="a"
                          href={href}
                          target="_blank"
                          rel="noopener noreferrer nofollow"
                          aria-label={t('game.ai_chat.open', 'Open link in a new tab')}
                        >
                          <Icon path={mdiOpenInNew} size={0.75} aria-hidden="true" />
                        </ActionIcon>
                      </Tooltip>
                    )}
                  </Group>
                </li>
              )
            })}
          </ul>
        )}
      </Stack>
    </Card>
  )

  return (
    <WithGameMonitor>
      <Stack gap="sm" w="100%" miw={0}>
        <header>
          <Title order={2} size="h3">
            {t('game.ai_chat.title', 'AI chat links')}
          </Title>
          <Text size="sm" c="var(--app-text-secondary)">
            {t(
              'game.ai_chat.subtitle',
              'Share links teams attached to solved challenges, newest first. Links open in a new tab.'
            )}
          </Text>
          {data?.required && (
            <Text size="sm" fw={600} data-ai-chat-required-note>
              {t('game.ai_chat.required_note', 'This event requires a disclosure after every solve.')}
            </Text>
          )}
        </header>
        <RecordFilters
          gameId={numId}
          items={data?.items}
          challenge={challengeFilter}
          label={t('game.ai_chat.challenge_filter', 'Challenge')}
          placeholder={t('game.ai_chat.all_challenges', 'All challenges')}
          noMatch={t('game.ai_chat.no_challenge_match', 'No matching challenge')}
          onChallengeChange={(value) => {
            setChallengeFilter(value)
            setPage(1)
          }}
          reset={
            filtered
              ? () => {
                  setChallengeFilter(null)
                  setStatusFilter('All')
                  setPage(1)
                }
              : undefined
          }
        >
          <Input.Wrapper label={t('game.ai_chat.status_filter', 'Status')}>
            <SegmentedControl
              aria-label={t('game.ai_chat.status_filter', 'Status')}
              value={statusFilter}
              onChange={(value) => {
                setStatusFilter(value as AiChatLinkStatus | 'All')
                setPage(1)
              }}
              data={[
                { value: 'All', label: t('game.ai_chat.status.all', 'All') },
                { value: 'Links', label: t('game.ai_chat.status.links', 'Links') },
                { value: 'NoAi', label: t('game.ai_chat.status.no_ai', 'No AI used') },
                { value: 'Missing', label: t('game.ai_chat.status.missing', 'Missing') },
              ]}
              data-ai-chat-status-filter
            />
          </Input.Wrapper>
        </RecordFilters>
        <RecordResults
          label={t('game.ai_chat.list_label', 'AI chat link records')}
          status={t('game.ai_chat.page_status', 'Page {{page}} of {{pages}} · {{total}} records', {
            page: activePage,
            pages: totalPages,
            total,
          })}
          page={activePage}
          pages={totalPages}
          onPageChange={setPage}
          loading={isLoading && !data}
          error={error}
          retry={() => mutate()}
          empty={
            data?.items.length === 0 && (
              <Empty
                bordered
                mdiPath={mdiRobotOutline}
                title={
                  filtered ? t('common.workspace.no_matches') : t('game.ai_chat.empty_title', 'No AI chat links yet')
                }
                description={
                  filtered
                    ? t('game.ai_chat.empty_filtered', 'No records match these filters.')
                    : t(
                        'game.ai_chat.empty_description',
                        'Links appear here after teams attach them to solved challenges.'
                      )
                }
              />
            )
          }
        >
          {data?.items.map(recordCard)}
        </RecordResults>
      </Stack>
      <AiChatHistoryModal gameId={numId} record={historyRecord} onClose={() => setHistoryRecord(null)} />
    </WithGameMonitor>
  )
}

export default AiChats
