import {
  Card,
  Grid,
  Group,
  ScrollArea,
  Stack,
  Table,
  Tabs,
  Text,
  Title,
  Skeleton,
  Badge,
  ActionIcon,
  Avatar,
  SegmentedControl,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import {
  mdiAccountGroup,
  mdiAccountMultiple,
  mdiDocker,
  mdiThumbUp,
  mdiThumbDown,
  mdiArrowLeftBold,
  mdiArrowRightBold,
  mdiRefresh,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import type { EChartsOption } from 'echarts'
import { FC, useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import useSWR from 'swr'
import { RequestError } from '@Components/RequestError'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { ScrollingText } from '@Components/ScrollingText'
import { AdminPage } from '@Components/admin/AdminPage'
import { EchartsContainer } from '@Components/charts/EchartsContainer'
import { startAdminDashboardRefresh } from '@Utils/AdminDashboardRefresh'
import { useUrlTab } from '@Hooks/useUrlTab'
import api, {
  AdminDashboardModel,
  DockerBridgeReadinessModel,
  ChallengeReviewDetailModel,
  CheatInfoModel,
  WriteupInfo,
  SubmissionTrendModel,
} from '@Api'
import classes from '@Styles/AdminDashboard.module.css'

const TABLE_PAGE_SIZE = 10
const DASHBOARD_SWR_CONFIG = {
  refreshInterval: 0,
  revalidateOnFocus: false,
  revalidateOnReconnect: false,
} as const

const StatLink: FC<{
  title: string
  value?: number
  icon: string
  to: string
  loading?: boolean
}> = ({ title, value, icon, to, loading }) => (
  <Link to={to} className={classes.statLink} aria-busy={loading || undefined}>
    <Group gap="xs">
      <Icon path={icon} size={0.85} aria-hidden="true" />
      <Text component="span" size="sm" c="dimmed">
        {title}
      </Text>
    </Group>
    {loading ? (
      <Skeleton height={28} width={50} mt={5} radius="sm" />
    ) : (
      <Text component="span" fw={700} className={classes.statValue}>
        {value ?? '—'}
      </Text>
    )}
  </Link>
)

const Dashboard: FC = () => {
  const { t } = useTranslation()
  const theme = useMantineTheme()
  const { colorScheme } = useMantineColorScheme()
  const [trendRange, setTrendRange] = useUrlTab('range', ['Day', 'Week', 'Month', 'Year'], 'Day')
  const [activityTab, setActivityTab] = useUrlTab('activity', ['reviews', 'writeups', 'cheats'], 'reviews')

  const {
    data: dashboard,
    error,
    isLoading,
    isValidating: isDashboardValidating,
    mutate: refreshDashboard,
  } = useSWR<AdminDashboardModel>(
    '/api/admin/dashboard',
    () => api.admin.adminGetDashboard().then((r) => r.data),
    DASHBOARD_SWR_CONFIG
  )

  const { data: bridgeReadiness, error: bridgeError, mutate: refreshBridge } = useSWR<DockerBridgeReadinessModel>(
    '/api/admin/runtime/docker-bridge',
    () => api.admin.adminGetDockerBridgeReadiness().then((response) => response.data),
    { refreshInterval: 30_000, revalidateOnFocus: true }
  )

  const {
    data: trends,
    error: trendError,
    isLoading: isTrendLoading,
    isValidating: isTrendValidating,
    mutate: refreshTrend,
  } = useSWR<SubmissionTrendModel[]>(
    `/api/admin/submissiontrend?range=${trendRange}`,
    () => api.admin.adminGetSubmissionTrend({ range: trendRange }).then((r) => r.data),
    DASHBOARD_SWR_CONFIG
  )

  // Trend Chart Option
  const trendOption: EChartsOption = {
    aria: {
      enabled: true,
      description: t(
        'interface.dashboard.submission_trend_description',
        'Submission volume over the selected time range.'
      ),
    },
    tooltip: { trigger: 'axis' },
    grid: { left: '3%', right: '4%', bottom: '3%', containLabel: true },
    xAxis: {
      type: 'category',
      boundaryGap: false,
      data:
        trends?.map((d) =>
          trendRange === 'Day' ? new Date(d.time).toLocaleTimeString() : new Date(d.time).toLocaleDateString()
        ) ?? [],
    },
    yAxis: { type: 'value' },
    series: [
      {
        name: t('interface.dashboard.submissions', 'Submissions'),
        type: 'line',
        stack: 'Total',
        areaStyle: {},
        data: trends?.map((d) => d.count) ?? [],
        smooth: true,
        showSymbol: false,
        color: theme.colors[theme.primaryColor][colorScheme === 'dark' ? 4 : 6],
      },
    ],
  }

  // Activity Tables State
  const [reviewPage, setReviewPage] = useState(1)
  const [writeupPage, setWriteupPage] = useState(1)
  const [cheatPage, setCheatPage] = useState(1)

  // Fetch Reviews
  const {
    data: reviewsData,
    error: reviewsError,
    isLoading: reviewsLoading,
    isValidating: reviewsValidating,
    mutate: refreshReviews,
  } = useSWR<ChallengeReviewDetailModel[]>(
    activityTab === 'reviews' ? ['/api/admin/reviews', reviewPage] : null,
    () =>
      api.admin
        .adminGetReviews({ count: TABLE_PAGE_SIZE, skip: (reviewPage - 1) * TABLE_PAGE_SIZE })
        .then((r) => (Array.isArray(r.data) ? r.data : (r.data as any).data)),
    DASHBOARD_SWR_CONFIG
  )

  // Fetch Writeups
  const {
    data: writeupsData,
    error: writeupsError,
    isLoading: writeupsLoading,
    isValidating: writeupsValidating,
    mutate: refreshWriteups,
  } = useSWR<WriteupInfo[]>(
    activityTab === 'writeups' ? ['/api/admin/writeups', writeupPage] : null,
    () =>
      api.admin
        .adminGetAllWriteups({ count: TABLE_PAGE_SIZE, skip: (writeupPage - 1) * TABLE_PAGE_SIZE })
        .then((r) => (Array.isArray(r.data) ? r.data : (r.data as any).data)),
    DASHBOARD_SWR_CONFIG
  )

  // Fetch Cheat Reports
  const {
    data: cheatsData,
    error: cheatsError,
    isLoading: cheatsLoading,
    isValidating: cheatsValidating,
    mutate: refreshCheats,
  } = useSWR<CheatInfoModel[]>(
    activityTab === 'cheats' ? ['/api/admin/cheat-reports', cheatPage] : null,
    () =>
      api.admin
        .adminGetCheatReports({ count: TABLE_PAGE_SIZE, skip: (cheatPage - 1) * TABLE_PAGE_SIZE })
        .then((r) => (Array.isArray(r.data) ? r.data : (r.data as any).data)),
    DASHBOARD_SWR_CONFIG
  )

  const refreshVisibleDashboard = useCallback(async () => {
    const refreshActivity =
      activityTab === 'reviews' ? refreshReviews : activityTab === 'writeups' ? refreshWriteups : refreshCheats
    await Promise.all([refreshDashboard(), refreshTrend(), refreshActivity(), refreshBridge()])
  }, [activityTab, refreshBridge, refreshCheats, refreshDashboard, refreshReviews, refreshTrend, refreshWriteups])

  useEffect(
    () =>
      startAdminDashboardRefresh({
        refresh: refreshVisibleDashboard,
        isActive: () => document.visibilityState === 'visible' && document.hasFocus() && window.navigator.onLine,
        subscribe: (listener) => {
          document.addEventListener('visibilitychange', listener)
          window.addEventListener('focus', listener)
          window.addEventListener('blur', listener)
          window.addEventListener('online', listener)
          window.addEventListener('offline', listener)
          return () => {
            document.removeEventListener('visibilitychange', listener)
            window.removeEventListener('focus', listener)
            window.removeEventListener('blur', listener)
            window.removeEventListener('online', listener)
            window.removeEventListener('offline', listener)
          }
        },
        setTimer: window.setTimeout.bind(window),
        clearTimer: window.clearTimeout.bind(window),
      }),
    [refreshVisibleDashboard, t]
  )

  const SimplePagination = ({
    page,
    setPage,
    currentLength,
  }: {
    page: number
    setPage: (p: number) => void
    currentLength: number
  }) => (
    <Group justify="flex-end" mt="md">
      <ActionIcon
        disabled={page <= 1}
        aria-label={t('common.pagination.previous', 'Previous page')}
        onClick={() => setPage(page - 1)}
      >
        <Icon path={mdiArrowLeftBold} size={1} />
      </ActionIcon>
      <Text fw="bold" size="sm">
        {page}
      </Text>
      <ActionIcon
        disabled={currentLength < TABLE_PAGE_SIZE}
        aria-label={t('common.pagination.next', 'Next page')}
        onClick={() => setPage(page + 1)}
      >
        <Icon path={mdiArrowRightBold} size={1} />
      </ActionIcon>
    </Group>
  )

  return (
    <AdminPage
      isLoading={isLoading && !dashboard}
      headerActions={
        <ActionIcon
          loading={isDashboardValidating || isTrendValidating}
          aria-label={t('interface.dashboard.refresh', 'Refresh dashboard')}
          onClick={() => void refreshVisibleDashboard().catch(() => undefined)}
        >
          <Icon path={mdiRefresh} size={1} aria-hidden />
        </ActionIcon>
      }
    >
      <Stack gap="lg" data-admin-overview>
        {bridgeReadiness?.warning && (
          <StatusAlert tone="warning" title={t('interface.dashboard.docker_bridge_warning_title', 'Container runtime bridge unavailable')}>
            {t('interface.dashboard.docker_bridge_warning', 'Docker could not attach a challenge container to its bridge. Check the host bridge and Docker daemon, then retry the same operation. RSCTF will not change host network interfaces.')}
          </StatusAlert>
        )}
        {bridgeError && !bridgeReadiness && (
          <StatusAlert tone="info">
            {t('interface.dashboard.docker_bridge_check_failed', 'Container runtime bridge readiness could not be checked.')}
          </StatusAlert>
        )}
        {error && (
          <RequestError
            name={t('common.workspace.dashboard', 'Dashboard')}
            stale={Boolean(dashboard)}
            retrying={isDashboardValidating}
            onRetry={refreshDashboard}
          />
        )}
        <div className={classes.stats} data-dashboard-stats>
          <StatLink
            title={t('interface.dashboard.users', 'Users')}
            value={dashboard?.systemStats.userCount}
            icon={mdiAccountMultiple}
            to="/admin/users"
            loading={isLoading}
          />

          <StatLink
            title={t('interface.dashboard.teams', 'Teams')}
            value={dashboard?.systemStats.teamCount}
            icon={mdiAccountGroup}
            to="/admin/teams"
            loading={isLoading}
          />

          <StatLink
            title={t('interface.dashboard.containers', 'Containers')}
            value={dashboard?.systemStats.activeContainerCount}
            icon={mdiDocker}
            to="/admin/instances"
            loading={isLoading}
          />
        </div>

        <Grid>
          {/* Trend Chart */}
          <Grid.Col span={{ base: 12, lg: 7 }}>
            <section className={classes.section}>
              <Group justify="space-between" mb="md">
                <Title order={2} size="h4">
                  {t('interface.dashboard.submission_trend', 'Submission Trend')}
                </Title>
                <SegmentedControl
                  size="xs"
                  aria-label={t('interface.dashboard.submission_trend_range', 'Submission trend range')}
                  value={trendRange}
                  onChange={setTrendRange}
                  data={[
                    { label: t('interface.dashboard.day', 'Day'), value: 'Day' },
                    { label: t('interface.dashboard.week', 'Week'), value: 'Week' },
                    { label: t('interface.dashboard.month', 'Month'), value: 'Month' },
                    { label: t('interface.dashboard.year', 'Year'), value: 'Year' },
                  ]}
                />
              </Group>
              {trendError && (
                <RequestError
                  name={t('interface.dashboard.submission_trend', 'Submission trend')}
                  stale={Boolean(trends)}
                  retrying={isTrendValidating}
                  onRetry={refreshTrend}
                />
              )}
              {isTrendLoading ? (
                <Skeleton h={300} radius="md" />
              ) : trends?.some((point) => point.count > 0) ? (
                <EchartsContainer
                  option={trendOption}
                  aria-label={t('interface.dashboard.submission_trend', 'Submission Trend')}
                  style={{ height: 300, width: '100%' }}
                />
              ) : !trendError ? (
                <Stack gap="xs" className={classes.emptyTrend}>
                  <Text size="sm" fw={600}>
                    {t('interface.dashboard.no_submission_activity', 'No submission activity')}
                  </Text>
                  <Text size="sm" c="dimmed">
                    {t(
                      'interface.dashboard.no_submission_activity_description',
                      'Submissions will appear here when competitors begin solving challenges in this time range.'
                    )}
                  </Text>
                </Stack>
              ) : null}
            </section>
          </Grid.Col>

          {/* Popular Games */}
          <Grid.Col span={{ base: 12, lg: 5 }}>
            <section className={classes.section}>
              <Title order={2} size="h4" mb="md">
                {t('interface.dashboard.popular_games', 'Popular Games')}
              </Title>
              <Stack gap="xs" hiddenFrom="sm">
                {dashboard?.topGames?.map((game) => (
                  <Card
                    component={Link}
                    to={`/games/${game.id}`}
                    key={game.id}
                    withBorder
                    padding="sm"
                    radius="md"
                    className={classes.popularGameMobileRow}
                  >
                    <Group justify="space-between" align="flex-start" wrap="nowrap">
                      <Group gap="sm" align="flex-start" wrap="nowrap" miw={0}>
                        <Avatar imageProps={{ loading: 'lazy' }} src={game.poster} radius="sm" size="sm" />
                        <Stack gap={4} miw={0}>
                          <Text fw={700} size="sm" lineClamp={2} title={game.title ?? ''}>
                            {game.title}
                          </Text>
                          <Group gap="sm" wrap="wrap">
                            <Group
                              gap={4}
                              role="group"
                              aria-label={`${t('interface.dashboard.users', 'Users')}: ${game.userCount ?? 0}`}
                            >
                              <Icon path={mdiAccountMultiple} size={0.7} aria-hidden />
                              <Text size="xs">{game.userCount ?? 0}</Text>
                            </Group>
                            <Group
                              gap={4}
                              role="group"
                              aria-label={`${t('interface.dashboard.teams', 'Teams')}: ${game.teamCount ?? 0}`}
                            >
                              <Icon path={mdiAccountGroup} size={0.7} aria-hidden />
                              <Text size="xs">{game.teamCount ?? 0}</Text>
                            </Group>
                          </Group>
                        </Stack>
                      </Group>
                      <Stack gap={0} align="flex-end" miw="4rem">
                        <Text
                          size="sm"
                          fw={700}
                          c={
                            game.averageRating && game.averageRating > 0.5
                              ? 'teal'
                              : game.averageRating !== undefined && game.averageRating !== null
                                ? 'red'
                                : 'dimmed'
                          }
                        >
                          {game.averageRating !== undefined && game.averageRating !== null
                            ? game.averageRating === 1
                              ? '100%'
                              : `${Math.round(game.averageRating * 100)}%`
                            : '-'}
                        </Text>
                        <Text size="xs" c="dimmed">
                          {game.reviewCount ?? 0} {t('interface.dashboard.reviews', 'Reviews').toLocaleLowerCase()}
                        </Text>
                      </Stack>
                    </Group>
                  </Card>
                ))}
                {dashboard && dashboard.topGames?.length === 0 && (
                  <Text ta="center" c="dimmed" py="md">
                    {t('common.content.no_data', 'No Data')}
                  </Text>
                )}
              </Stack>
              <ScrollArea
                type="auto"
                offsetScrollbars
                visibleFrom="sm"
                className={classes.popularGamesScroll}
                viewportProps={{
                  tabIndex: 0,
                  'aria-label': t('interface.dashboard.popular_games_scroll', 'Scrollable popular games table'),
                }}
              >
                <Table miw={360} horizontalSpacing="xs">
                  <Table.Caption className="app-sr-only">
                    {t('interface.dashboard.popular_games', 'Popular Games')}
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('common.label.game')}</Table.Th>
                      <Table.Th scope="col">{t('interface.dashboard.participants', 'Participants')}</Table.Th>
                      <Table.Th scope="col">{t('interface.dashboard.reviews', 'Reviews')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {dashboard?.topGames?.map((game) => (
                      <Table.Tr key={game.id}>
                        <Table.Td>
                          <Group gap="sm" wrap="nowrap">
                            <Avatar imageProps={{ loading: 'lazy' }} src={game.poster} radius="sm" size="sm" />
                            <ScrollingText text={game.title ?? ''} maw="7rem" />
                          </Group>
                        </Table.Td>
                        <Table.Td>
                          <Stack gap={0}>
                            <Group gap="xs">
                              <Icon path={mdiAccountMultiple} size={0.8} />
                              <Text size="sm">{game.userCount ?? 0}</Text>
                            </Group>
                            <Group gap="xs">
                              <Icon path={mdiAccountGroup} size={0.8} />
                              <Text size="sm">{game.teamCount ?? 0}</Text>
                            </Group>
                          </Stack>
                        </Table.Td>
                        <Table.Td>
                          <Group gap="xs">
                            <Text
                              size="sm"
                              fw="bold"
                              c={
                                game.averageRating && game.averageRating > 0.5
                                  ? 'teal'
                                  : game.averageRating !== undefined && game.averageRating !== null
                                    ? 'red'
                                    : 'dimmed'
                              }
                            >
                              {game.averageRating !== undefined && game.averageRating !== null
                                ? game.averageRating === 1
                                  ? '100%'
                                  : `${Math.round(game.averageRating * 100)}%`
                                : '-'}
                            </Text>
                            <Text size="xs" c="dimmed">
                              ({game.reviewCount ?? 0})
                            </Text>
                          </Group>
                        </Table.Td>
                      </Table.Tr>
                    ))}
                    {dashboard && dashboard.topGames?.length === 0 && (
                      <Table.Tr>
                        <Table.Td colSpan={3} align="center" c="dimmed">
                          {t('common.content.no_data', 'No Data')}
                        </Table.Td>
                      </Table.Tr>
                    )}
                  </Table.Tbody>
                </Table>
              </ScrollArea>
            </section>
          </Grid.Col>
        </Grid>

        {/* Recent Activity Tabs */}
        <section className={classes.activity}>
          <Tabs value={activityTab} onChange={setActivityTab}>
            <Tabs.List>
              <Tabs.Tab value="reviews">{t('interface.dashboard.recent_reviews', 'Recent Reviews')}</Tabs.Tab>
              <Tabs.Tab value="writeups">{t('interface.dashboard.recent_writeups', 'Recent Writeups')}</Tabs.Tab>
              <Tabs.Tab value="cheats">{t('interface.dashboard.recent_cheats', 'Recent Cheat Reports')}</Tabs.Tab>
            </Tabs.List>

            <Tabs.Panel value="reviews" pt="xs">
              {reviewsError && (
                <RequestError
                  name={t('interface.dashboard.recent_reviews', 'Recent reviews')}
                  stale={Boolean(reviewsData)}
                  retrying={reviewsValidating}
                  onRetry={refreshReviews}
                />
              )}
              {reviewsLoading && !reviewsData && <Skeleton h={80} />}
              <ScrollArea
                viewportProps={{
                  tabIndex: 0,
                  'aria-label': t('interface.dashboard.recent_reviews_scroll', 'Scrollable recent challenge reviews'),
                }}
              >
                <Table striped highlightOnHover style={{ minWidth: 700 }}>
                  <Table.Caption className="app-sr-only">
                    {t('interface.dashboard.recent_reviews', 'Recent Reviews')}
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('common.label.user')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.game')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.challenge')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.rating')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.comment')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.time')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {reviewsData?.map((r) => (
                      <Table.Tr key={r.id}>
                        <Table.Td>
                          <ScrollingText text={r.userName ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          <ScrollingText text={r.gameTitle ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          <ScrollingText text={r.challengeName ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          {r.rating === 2 && (
                            <Group gap={4} c="teal">
                              <Icon path={mdiThumbUp} size={0.8} />
                              <Text size="xs">{t('interface.dashboard.positive_review', 'Positive')}</Text>
                            </Group>
                          )}
                          {r.rating === 1 && (
                            <Group gap={4} c="red">
                              <Icon path={mdiThumbDown} size={0.8} />
                              <Text size="xs">{t('interface.dashboard.negative_review', 'Negative')}</Text>
                            </Group>
                          )}
                        </Table.Td>
                        <Table.Td>
                          <Text truncate maw={300}>
                            {r.comment}
                          </Text>
                        </Table.Td>
                        <Table.Td>{new Date(r.submitTimeUtc!).toLocaleString()}</Table.Td>
                      </Table.Tr>
                    ))}
                    {reviewsData?.length === 0 && !reviewsError && (
                      <Table.Tr>
                        <Table.Td colSpan={6} align="center" c="dimmed">
                          {t('common.content.no_data', 'No Data')}
                        </Table.Td>
                      </Table.Tr>
                    )}
                  </Table.Tbody>
                </Table>
                <SimplePagination page={reviewPage} setPage={setReviewPage} currentLength={reviewsData?.length ?? 0} />
              </ScrollArea>
            </Tabs.Panel>

            <Tabs.Panel value="writeups" pt="xs">
              {writeupsError && (
                <RequestError
                  name={t('interface.dashboard.recent_writeups', 'Recent writeups')}
                  stale={Boolean(writeupsData)}
                  retrying={writeupsValidating}
                  onRetry={refreshWriteups}
                />
              )}
              {writeupsLoading && !writeupsData && <Skeleton h={80} />}
              <ScrollArea
                viewportProps={{
                  tabIndex: 0,
                  'aria-label': t('interface.dashboard.recent_writeups_scroll', 'Scrollable recent writeups'),
                }}
              >
                <Table striped highlightOnHover style={{ minWidth: 700 }}>
                  <Table.Caption className="app-sr-only">
                    {t('interface.dashboard.recent_writeups', 'Recent Writeups')}
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('common.label.team')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.game')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.download')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {writeupsData?.map((w) => (
                      <Table.Tr key={w.id}>
                        <Table.Td>
                          <ScrollingText text={w.team?.name ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          <ScrollingText text={w.gameTitle ?? ''} maw="15rem" />
                        </Table.Td>
                        <Table.Td>
                          {w.url && (
                            <Badge color="blue" component="a" href={w.url} target="_blank" rel="noreferrer">
                              {t('common.label.download', 'Download')}
                            </Badge>
                          )}
                        </Table.Td>
                      </Table.Tr>
                    ))}
                    {writeupsData?.length === 0 && !writeupsError && (
                      <Table.Tr>
                        <Table.Td colSpan={3} align="center" c="dimmed">
                          {t('common.content.no_data', 'No Data')}
                        </Table.Td>
                      </Table.Tr>
                    )}
                  </Table.Tbody>
                </Table>
                <SimplePagination
                  page={writeupPage}
                  setPage={setWriteupPage}
                  currentLength={writeupsData?.length ?? 0}
                />
              </ScrollArea>
            </Tabs.Panel>

            <Tabs.Panel value="cheats" pt="xs">
              {cheatsError && (
                <RequestError
                  name={t('interface.dashboard.recent_cheats', 'Recent cheat reports')}
                  stale={Boolean(cheatsData)}
                  retrying={cheatsValidating}
                  onRetry={refreshCheats}
                />
              )}
              {cheatsLoading && !cheatsData && <Skeleton h={80} />}
              <ScrollArea
                viewportProps={{
                  tabIndex: 0,
                  'aria-label': t('interface.dashboard.recent_cheats_scroll', 'Scrollable recent cheat reports'),
                }}
              >
                <Table striped highlightOnHover style={{ minWidth: 700 }}>
                  <Table.Caption className="app-sr-only">
                    {t('interface.dashboard.recent_cheats', 'Recent Cheat Reports')}
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('common.label.user')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.team')}</Table.Th>
                      <Table.Th scope="col">{t('common.label.challenge')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {cheatsData?.map((c, idx) => (
                      <Table.Tr key={idx}>
                        <Table.Td>
                          <ScrollingText text={c.submission?.user ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          <ScrollingText text={c.submission?.team ?? ''} maw="10rem" />
                        </Table.Td>
                        <Table.Td>
                          <ScrollingText text={c.submission?.challenge ?? ''} maw="10rem" />
                        </Table.Td>
                      </Table.Tr>
                    ))}
                    {cheatsData?.length === 0 && !cheatsError && (
                      <Table.Tr>
                        <Table.Td colSpan={3} align="center" c="dimmed">
                          {t('common.content.no_data', 'No Data')}
                        </Table.Td>
                      </Table.Tr>
                    )}
                  </Table.Tbody>
                </Table>
                <SimplePagination page={cheatPage} setPage={setCheatPage} currentLength={cheatsData?.length ?? 0} />
              </ScrollArea>
            </Tabs.Panel>
          </Tabs>
        </section>
      </Stack>
    </AdminPage>
  )
}

export default Dashboard
