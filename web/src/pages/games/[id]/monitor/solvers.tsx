import { ActionIcon, Badge, Card, Group, Stack, Text, Title, Tooltip } from '@mantine/core'
import { mdiCodeBraces, mdiDownload } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { WithGameMonitor } from '@Components/WithGameMonitor'
import { aiChatDelayLabel } from '@Components/monitor/AiChatHistoryModal'
import { RecordFilters, RecordHeading, RecordResults } from '@Components/monitor/MonitorRecords'
import classes from '@Components/monitor/MonitorRecords.module.css'
import { downloadBlob } from '@Utils/ApiHelper'
import { useLanguage } from '@Utils/I18n'
import { HunamizeSize } from '@Utils/Shared'
import api, { SolverUploadRecord, SolverUploadVersion } from '@Api'

const ITEM_COUNT_PER_PAGE = 50

const Solvers: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { t } = useTranslation()
  const { locale } = useLanguage()

  const [activePage, setPage] = useState(1)
  const [challengeFilter, setChallengeFilter] = useState<string | null>(null)
  const challengeId = challengeFilter ? Number(challengeFilter) : undefined
  const [downloading, setDownloading] = useState(false)

  const { data, error, isLoading, mutate } = api.game.useGameListSolverUploads(
    numId,
    { count: ITEM_COUNT_PER_PAGE, skip: (activePage - 1) * ITEM_COUNT_PER_PAGE, challengeId },
    { refreshInterval: 0, revalidateOnFocus: false, keepPreviousData: false },
    numId > 0
  )

  const total = data?.total ?? 0
  const totalPages = Math.max(1, Math.ceil(total / ITEM_COUNT_PER_PAGE))
  const formatTime = (time: number) => dayjs(time).locale(locale).format('SL LTS')

  const onDownload = (record: SolverUploadRecord, version: SolverUploadVersion) =>
    downloadBlob(
      `monitor:solver:${version.id}`,
      () => api.game.gameDownloadSolverUpload(numId, version.id, { format: 'blob' }),
      setDownloading,
      t,
      `${record.teamName}-${record.challengeTitle}-v${version.version}-${version.fileName}`
    )

  const versionRow = (record: SolverUploadRecord, version: SolverUploadVersion) => (
    <li key={version.id} className={classes.entry}>
      <Stack gap={4} miw={0}>
        <Group gap={6}>
          <Badge size="sm" variant="light" tt="none">
            {t('game.solver.version', 'v{{version}}', { version: version.version })}
          </Badge>
          <Text size="sm" fw={600} miw={0}>
            {version.fileName}
          </Text>
          <Text size="xs" c="dimmed">
            {HunamizeSize(version.sizeBytes)}
          </Text>
        </Group>
        <div className={classes.metadata}>
          <time dateTime={new Date(version.uploadedAt).toISOString()}>{formatTime(version.uploadedAt)}</time>
          {version.uploadedBy && (
            <span>{t('game.solver.uploaded_by', 'by {{user}}', { user: version.uploadedBy })}</span>
          )}
          {version.secondsSinceSolve !== null && <span>{aiChatDelayLabel(t, version.secondsSinceSolve)}</span>}
        </div>
        <Text size="xs" ff="monospace" className={classes.literal}>
          SHA-256 {version.sha256}
        </Text>
      </Stack>
      <Tooltip label={t('game.solver.download', 'Download')}>
        <ActionIcon
          disabled={downloading}
          aria-label={t('game.solver.download_label', 'Download {{file}} version {{version}}', {
            file: version.fileName,
            version: version.version,
          })}
          onClick={() => void onDownload(record, version)}
        >
          <Icon path={mdiDownload} size={0.75} aria-hidden="true" />
        </ActionIcon>
      </Tooltip>
    </li>
  )

  const recordCard = (record: SolverUploadRecord) => (
    <Card
      key={`${record.participationId}:${record.challengeId}`}
      withBorder
      p="md"
      component="li"
      className={classes.record}
      data-solver-record
    >
      <Stack gap="sm">
        <Group gap="xs" align="flex-start" justify="space-between">
          <RecordHeading record={record} teamLabel={t('game.solver.team', 'Team')} />
          {record.solvedAt !== null && (
            <Text size="xs" c="var(--app-text-muted)">
              {t('game.solver.solved_at', 'Solved {{time}}', { time: formatTime(record.solvedAt) })}
            </Text>
          )}
          <Badge size="sm" variant="light" tt="none">
            {t('game.solver.version_count', '{{count}} versions', { count: record.versions.length })}
          </Badge>
        </Group>
        <ul className={classes.entries}>{record.versions.map((version) => versionRow(record, version))}</ul>
      </Stack>
    </Card>
  )

  return (
    <WithGameMonitor>
      <Stack gap="sm" w="100%" miw={0}>
        <header>
          <Title order={2} size="h3">
            {t('game.solver.title', 'Solver uploads')}
          </Title>
          <Text size="sm" c="var(--app-text-secondary)">
            {t(
              'game.solver.subtitle',
              'Solvers teams uploaded after solving, most recent first. Every version is kept; files download as attachments and are never opened in the browser.'
            )}
          </Text>
        </header>
        <RecordFilters
          gameId={numId}
          items={data?.items}
          challenge={challengeFilter}
          label={t('game.solver.challenge_filter', 'Challenge')}
          placeholder={t('game.solver.all_challenges', 'All challenges')}
          noMatch={t('game.solver.no_challenge_match', 'No matching challenge')}
          onChallengeChange={(value) => {
            setChallengeFilter(value)
            setPage(1)
          }}
          reset={
            challengeFilter
              ? () => {
                  setChallengeFilter(null)
                  setPage(1)
                }
              : undefined
          }
        />
        <RecordResults
          label={t('game.solver.list_label', 'Solver upload records')}
          status={t('game.solver.page_status', 'Page {{page}} of {{pages}} · {{total}} records', {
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
                mdiPath={mdiCodeBraces}
                title={
                  challengeFilter
                    ? t('common.workspace.no_matches')
                    : t('game.solver.empty_title', 'No solvers uploaded yet')
                }
                description={
                  challengeFilter
                    ? t('game.solver.empty_filtered', 'No records match this filter.')
                    : t(
                        'game.solver.empty_description',
                        'Solvers appear here after teams upload them to solved challenges.'
                      )
                }
              />
            )
          }
        >
          {data?.items.map(recordCard)}
        </RecordResults>
      </Stack>
    </WithGameMonitor>
  )
}

export default Solvers
