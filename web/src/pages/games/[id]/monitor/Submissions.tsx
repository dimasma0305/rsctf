import {
  ActionIcon,
  Group,
  Paper,
  Select,
  Table,
  Text,
  Tooltip,
  VisuallyHidden,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import { useDebouncedValue } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import {
  mdiCheck,
  mdiClose,
  mdiCrosshairsQuestion,
  mdiDotsHorizontal,
  mdiDownload,
  mdiExclamationThick,
  mdiFlag,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import cx from 'clsx'
import dayjs from 'dayjs'
import { FC, useCallback, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { WithGameMonitor } from '@Components/WithGameMonitor'
import { MonitorFeedToolbar } from '@Components/monitor/MonitorFeedToolbar'
import { LoadingState } from '@Components/ui/LoadingState'
import { RetryButton } from '@Components/ui/RetryButton'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { TableViewport } from '@Components/ui/TableViewport'
import { downloadBlob } from '@Utils/ApiHelper'
import { useLanguage } from '@Utils/I18n'
import { LatestRequest } from '@Utils/LatestRequest'
import {
  currentMonitorBufferRows,
  currentMonitorSnapshotRows,
  mergeSubmissionBuffer,
  monitorCursorPushIsCurrent,
  monitorSnapshotIsCurrent,
  receiveMonitorSubmissions,
  rebaseSubmissionBuffer,
  type ScopedMonitorSnapshot,
  submissionMonitorFilterScope,
  submissionMonitorIdentity,
  unreconciledMonitorRows,
} from '@Utils/MonitorFeed'
import { OPERATOR_FALLBACK_POLL_MS } from '@Utils/SignalRRecovery'
import { useViewerIdentity } from '@Utils/ViewerIdentity'
import { useGame, useGameStatus, useRevalidateWhenPollingStops } from '@Hooks/useGame'
import { useRecoveringHub } from '@Hooks/useRecoveringHub'
import api, { AnswerResult, MonitorSubmission } from '@Api'
import tableClasses from '@Styles/Table.module.css'
import classes from './Submissions.module.css'

const ITEM_COUNT_PER_PAGE = 50
const BACKFILL_PAGE_SIZE = 100
const MAX_BACKFILL_PAGES = 10
const MAX_BUFFERED_SUBMISSIONS = 500

const AnswerResultIconMap = (size: number) => {
  const theme = useMantineTheme()
  const { colorScheme } = useMantineColorScheme()

  const colorIdx = colorScheme === 'dark' ? 4 : 7

  return new Map([
    [AnswerResult.Accepted, { path: mdiCheck, size, color: theme.colors.green[colorIdx] }],
    [AnswerResult.Partial, { path: mdiCheck, size, color: theme.colors.blue[colorIdx] }],
    [AnswerResult.WrongAnswer, { path: mdiClose, size, color: theme.colors.red[colorIdx] }],
    [AnswerResult.NotFound, { path: mdiCrosshairsQuestion, size, color: theme.colors.gray[colorIdx] }],
    [AnswerResult.CheatDetected, { path: mdiExclamationThick, size, color: theme.colors.orange[colorIdx] }],
    [AnswerResult.FlagSubmitted, { path: mdiDotsHorizontal, size, color: theme.colors.gray[colorIdx] }],
  ])
}

const Submissions: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')

  const [activePage, setPage] = useState(1)
  const [search, setSearch] = useState('')
  const [debouncedSearch] = useDebouncedValue(search, 500)
  const [type, setType] = useState<AnswerResult | 'All'>('All')
  const { scope: viewerScope } = useViewerIdentity()
  const feedScope = JSON.stringify([viewerScope, numId])
  const snapshotScope = JSON.stringify([feedScope, activePage, type, debouncedSearch])
  const submissionFilterScope = submissionMonitorFilterScope(feedScope, type, debouncedSearch)

  const [, update] = useState(0)
  const newSubmissions = useRef<readonly MonitorSubmission[]>([])
  const bufferedSubmissionScope = useRef(submissionFilterScope)
  const submissionCursor = useRef(0)
  const cursorInitialized = useRef(false)
  const activeFeedScope = useRef(feedScope)
  const activeSnapshotScope = useRef(snapshotScope)
  const activeSubmissionFilterScope = useRef(submissionFilterScope)
  const latestSnapshotRequest = useRef(0)
  const [submissionSnapshot, setSubmissionSnapshot] = useState<ScopedMonitorSnapshot<MonitorSubmission>>()
  const [failure, setFailure] = useState<{ scope: string; message: string }>()
  const snapshotError = failure?.scope === snapshotScope ? failure.message : null
  const submissions = currentMonitorSnapshotRows(snapshotScope, submissionSnapshot)
  const submissionRequest = useRef(new LatestRequest())
  const recoveryRequest = useRef(new LatestRequest())
  const [disabled, setDisabled] = useState(false)

  const { game } = useGame(numId)
  const { finished, status: gameStatus } = useGameStatus(game)
  const monitorConnectionActive = Boolean(game?.end) && !finished

  const iconMap = AnswerResultIconMap(0.8)

  const { t } = useTranslation()
  const { locale } = useLanguage()
  const viewport = useRef<HTMLDivElement>(null)

  useEffect(() => {
    activeFeedScope.current = feedScope
    activeSnapshotScope.current = snapshotScope
    activeSubmissionFilterScope.current = submissionFilterScope
  }, [feedScope, snapshotScope, submissionFilterScope])

  useEffect(() => {
    viewport.current?.scrollTo({ top: 0, behavior: 'auto' })
  }, [activePage, viewport])

  const loadSnapshot = useCallback(async () => {
    const requestId = ++latestSnapshotRequest.current
    const res = await submissionRequest.current.run((signal) =>
      api.game.gameSubmissionPage(
        numId,
        {
          type: type === 'All' ? undefined : type,
          count: ITEM_COUNT_PER_PAGE,
          skip: (activePage - 1) * ITEM_COUNT_PER_PAGE,
          search: debouncedSearch || undefined,
        },
        { signal }
      )
    )
    if (
      !res ||
      !monitorSnapshotIsCurrent(activeSnapshotScope.current, snapshotScope, latestSnapshotRequest.current, requestId)
    ) {
      return
    }
    setFailure(undefined)
    setSubmissionSnapshot({ scope: snapshotScope, rows: res.data })
    return res.data
  }, [activePage, type, debouncedSearch, numId, snapshotScope])

  const fetchSubmissions = useCallback(async () => {
    const scope = activeSnapshotScope.current
    const pending = loadSnapshot()
    const requestId = latestSnapshotRequest.current
    try {
      return await pending
    } catch {
      if (monitorSnapshotIsCurrent(activeSnapshotScope.current, scope, latestSnapshotRequest.current, requestId)) {
        setFailure({ scope, message: t('game.notification.fetch_failed.submission') })
      }
    }
  }, [loadSnapshot, t])

  const mergeIncomingSubmissions = useCallback(
    (incoming: readonly MonitorSubmission[]) => {
      if (incoming.length === 0 || activeSubmissionFilterScope.current !== submissionFilterScope) return
      const buffered = currentMonitorBufferRows(
        submissionFilterScope,
        bufferedSubmissionScope.current,
        newSubmissions.current
      )
      const received = receiveMonitorSubmissions(incoming, buffered, MAX_BUFFERED_SUBMISSIONS, type, debouncedSearch)
      if (!received.accepted) return
      bufferedSubmissionScope.current = submissionFilterScope
      newSubmissions.current = received.rows
      update((version) => version + 1)
    },
    [debouncedSearch, submissionFilterScope, type]
  )

  const rebaseAtCheckpoint = useCallback((checkpoint: number) => {
    newSubmissions.current = rebaseSubmissionBuffer(newSubmissions.current, checkpoint)
    update((version) => version + 1)
  }, [])

  useEffect(() => {
    submissionCursor.current = 0
    cursorInitialized.current = false
    newSubmissions.current = []
    setSubmissionSnapshot(undefined)
    update((version) => version + 1)
    return () => {
      submissionRequest.current.cancel()
      recoveryRequest.current.cancel()
    }
  }, [feedScope])

  useEffect(() => {
    void fetchSubmissions()

    if (activePage === 1) {
      newSubmissions.current = []
    }

    return () => submissionRequest.current.cancel()
  }, [activePage, fetchSubmissions])

  const reconcileSubmissions = useCallback(
    () =>
      recoveryRequest.current.run(async (signal) => {
        const requestedFeedScope = feedScope
        const requestedSubmissionFilterScope = submissionFilterScope
        const isCurrent = () =>
          activeFeedScope.current === requestedFeedScope &&
          activeSubmissionFilterScope.current === requestedSubmissionFilterScope &&
          !signal.aborted

        if (!cursorInitialized.current) {
          const checkpoint = await api.game.gameSubmissionBackfill(numId, {}, { signal })
          if (!isCurrent()) return
          const snapshot = await loadSnapshot()
          if (!isCurrent() || snapshot === undefined) return
          rebaseAtCheckpoint(checkpoint.data.nextCursor)
          submissionCursor.current = checkpoint.data.nextCursor
          cursorInitialized.current = true
          return
        }

        let cursor = submissionCursor.current
        for (let page = 0; page < MAX_BACKFILL_PAGES && isCurrent(); page += 1) {
          const response = await api.game.gameSubmissionBackfill(
            numId,
            { after: cursor, limit: BACKFILL_PAGE_SIZE },
            { signal }
          )
          if (!isCurrent()) return
          if (response.data.nextCursor < cursor || (response.data.nextCursor === cursor && response.data.hasMore)) {
            throw new Error('Monitor submission backfill cursor did not advance')
          }
          mergeIncomingSubmissions(response.data.submissions)
          cursor = response.data.nextCursor
          submissionCursor.current = cursor
          if (!response.data.hasMore) {
            await loadSnapshot()
            return
          }
        }

        if (!isCurrent()) return
        // Cap recovery at ten pages so an idle tab cannot monopolize the API.
        // A fresh authoritative snapshot/checkpoint replaces an older gap.
        const checkpoint = await api.game.gameSubmissionBackfill(numId, {}, { signal })
        if (!isCurrent()) return
        const snapshot = await loadSnapshot()
        if (!isCurrent() || snapshot === undefined) return
        rebaseAtCheckpoint(checkpoint.data.nextCursor)
        submissionCursor.current = Math.max(submissionCursor.current, checkpoint.data.nextCursor)
      }),
    [feedScope, loadSnapshot, mergeIncomingSubmissions, numId, rebaseAtCheckpoint, submissionFilterScope]
  )

  const { waitForStop: waitForMonitorHubStop } = useRecoveringHub({
    active: monitorConnectionActive,
    url: `/hub/monitor?game=${numId}`,
    ownerKey: gameStatus,
    handlers: {
      ReceivedSubmissions: (raw) => {
        const message = raw as MonitorSubmission
        if (
          !monitorCursorPushIsCurrent(
            activeFeedScope.current,
            feedScope,
            false,
            cursorInitialized.current,
            submissionCursor.current,
            message.cursor
          )
        )
          return
        mergeIncomingSubmissions([message])
      },
    },
    revalidate: reconcileSubmissions,
    pollingIntervalMs: OPERATOR_FALLBACK_POLL_MS,
    onConnected: () =>
      showNotification({
        color: 'teal',
        message: t('game.notification.connected.submission'),
        icon: <Icon path={mdiCheck} size={1} />,
      }),
  })

  // Keep the final request separate from hub ownership and fence it behind the
  // completed stop. A commit whose boundary broadcast loses the listener is
  // therefore present in the one post-stop authoritative reconciliation.
  useRevalidateWhenPollingStops(monitorConnectionActive, reconcileSubmissions, waitForMonitorHubStop)

  const currentBufferedSubmissions = currentMonitorBufferRows(
    submissionFilterScope,
    bufferedSubmissionScope.current,
    newSubmissions.current
  )
  const bufferedSubmissions =
    activePage === 1
      ? unreconciledMonitorRows(currentBufferedSubmissions, submissions ?? [], submissionMonitorIdentity)
      : []
  const visibleSubmissions =
    activePage === 1
      ? mergeSubmissionBuffer(bufferedSubmissions, submissions ?? [], ITEM_COUNT_PER_PAGE)
      : (submissions ?? [])

  const resultLabels: Record<AnswerResult, string> = {
    [AnswerResult.Accepted]: t('game.event.answer.accepted'),
    [AnswerResult.Partial]: t('game.event.answer.partial', 'Partial progress'),
    [AnswerResult.WrongAnswer]: t('game.event.answer.wrong'),
    [AnswerResult.CheatDetected]: t('game.tab.monitor.cheat'),
    [AnswerResult.NotFound]: t('game.event.answer.not_found'),
    [AnswerResult.FlagSubmitted]: t('game.event.answer.submitted'),
  }
  const resultOptions = Object.values(AnswerResult)
    .filter((value) => value !== AnswerResult.FlagSubmitted)
    .map((value) => ({ value, label: resultLabels[value] }))
  const resultLabel = t('game.label.submissions.result_filter', 'Result')
  const downloadLabel = [t('common.label.download'), t('game.button.download.submissionsheet')].join(' ')
  const teamLabel = t('common.label.team')
  const userLabel = t('common.label.user')
  const challengeLabel = t('common.label.challenge')
  const flagLabel = t('common.label.flag')

  const rows = visibleSubmissions.map((item, i) => (
    <Table.Tr
      key={item.id}
      role="row"
      className={cx(classes.row, i === 0 && bufferedSubmissions.length > 0 && tableClasses.fade)}
    >
      <Table.Td role="cell">
        <Group gap={6} wrap="nowrap" className={classes.result}>
          <Icon {...iconMap.get(item.status)!} aria-hidden="true" />
          <Text component="span" size="sm" fw={600}>
            {resultLabels[item.status]}
          </Text>
        </Group>
      </Table.Td>
      <Table.Td role="cell" className={classes.time}>
        {dayjs(item.time).locale(locale).format('SL HH:mm:ss')}
      </Table.Td>
      {[
        { label: teamLabel, value: item.team, weight: 600 },
        { label: userLabel, value: item.user },
        { label: challengeLabel, value: item.challenge },
      ].map(({ label, value, weight }) => (
        <Table.Td key={label} role="cell" className={classes.identity}>
          <span className={classes.compactLabel} aria-hidden="true">
            {label}
          </span>
          <Text component="bdi" size="sm" fw={weight}>
            {value ?? '—'}
          </Text>
        </Table.Td>
      ))}
      <Table.Td role="cell" className={classes.flag}>
        <span className={classes.compactLabel} aria-hidden="true">
          {flagLabel}
        </span>
        <code className={classes.answer}>{item.answer}</code>
      </Table.Td>
    </Table.Tr>
  ))

  const onDownloadSubmissionSheet = () =>
    downloadBlob(
      `monitor:submissions:${numId}`,
      () => api.game.gameSubmissionSheet(numId, { format: 'blob' }),
      setDisabled,
      t,
      `Submission_${numId}_${Date.now()}.xlsx`
    )

  return (
    <WithGameMonitor>
      <MonitorFeedToolbar
        searchLabel={t('game.label.submissions.search', 'Search submissions')}
        search={search}
        onSearchChange={setSearch}
        filterActive={type !== 'All'}
        onResetFilter={() => setType('All')}
        page={activePage}
        hasNext={!!submissions && submissions.length >= ITEM_COUNT_PER_PAGE}
        onPageChange={setPage}
        action={
          <Tooltip label={downloadLabel}>
            <ActionIcon aria-label={downloadLabel} loading={disabled} onClick={onDownloadSubmissionSheet}>
              <Icon path={mdiDownload} size={0.9} aria-hidden="true" />
            </ActionIcon>
          </Tooltip>
        }
      >
        <Select
          label={resultLabel}
          allowDeselect={false}
          value={type}
          data={[{ value: 'All', label: t('game.label.notice_type.all') }, ...resultOptions]}
          onChange={(value) => {
            setType(resultOptions.find((option) => option.value === value)?.value ?? 'All')
            setPage(1)
          }}
        />
      </MonitorFeedToolbar>
      {snapshotError && (
        <StatusAlert tone="error" action={<RetryButton onRetry={fetchSubmissions} />}>
          {snapshotError}
        </StatusAlert>
      )}
      {snapshotError && visibleSubmissions.length === 0 ? null : !submissions && visibleSubmissions.length === 0 ? (
        <Paper withBorder>
          <LoadingState showLabel height="12rem" />
        </Paper>
      ) : visibleSubmissions.length === 0 ? (
        <Empty
          bordered
          mdiPath={mdiFlag}
          title={t('game.label.submissions.empty', 'No submissions on this page')}
          description={type !== 'All' || debouncedSearch ? t('common.workspace.challenge_filter_hint') : undefined}
        />
      ) : (
        <Paper withBorder className={classes.feed}>
          <TableViewport
            viewportRef={viewport}
            h="clamp(14rem, 68dvh, 52rem)"
            label={t('game.label.submissions.table_caption', 'Game submissions')}
          >
            {/* Explicit roles retain table navigation when compact rows use CSS grid. */}
            <Table role="table" className={cx(tableClasses.table, classes.results)} verticalSpacing="sm">
              <Table.Caption>
                <VisuallyHidden>{t('game.label.submissions.table_caption', 'Game submissions')}</VisuallyHidden>
              </Table.Caption>
              <Table.Thead className={classes.header}>
                <Table.Tr>
                  <Table.Th scope="col">{resultLabel}</Table.Th>
                  <Table.Th scope="col">{t('common.label.time')}</Table.Th>
                  <Table.Th scope="col">{teamLabel}</Table.Th>
                  <Table.Th scope="col">{userLabel}</Table.Th>
                  <Table.Th scope="col">{challengeLabel}</Table.Th>
                  <Table.Th scope="col" w="26%">
                    {flagLabel}
                  </Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody role="rowgroup">{rows}</Table.Tbody>
            </Table>
          </TableViewport>
        </Paper>
      )}
    </WithGameMonitor>
  )
}

export default Submissions
