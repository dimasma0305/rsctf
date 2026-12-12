import { Anchor, Box, Group, Skeleton, Stack, Text, Title } from '@mantine/core'
import { mdiFlagCheckered, mdiAccountGroupOutline, mdiBookOpenPageVariantOutline, mdiPinOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { useSWRConfig } from 'swr'
import { Empty } from '@Components/Empty'
import { GameStatus } from '@Components/GameCard'
import { PageHeader } from '@Components/PageHeader'
import { PostCard, PostFeedSkeleton } from '@Components/PostCard'
import { RecentGame, RecentGameSkeleton } from '@Components/RecentGame'
import { WithNavBar } from '@Components/WithNavbar'
import { WorkspaceLinks } from '@Components/WorkspaceLinks'
import { RetryButton } from '@Components/ui/RetryButton'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { invalidatePostPageCaches, postFeedSWRConfig } from '@Utils/PostFeed'
import { useServerNow } from '@Utils/ServerClock'
import { showErrorMsg } from '@Utils/Shared'
import { OnceSWRConfig } from '@Hooks/useConfig'
import { getGameStatus, useRecentGames } from '@Hooks/useGame'
import { usePageTitle } from '@Hooks/usePageTitle'
import { useUser } from '@Hooks/useUser'
import api, { GameMembershipFilter, ParticipationStatus, PostInfoModel } from '@Api'
import classes from '@Styles/Index.module.css'

const Home: FC = () => {
  const { t } = useTranslation()
  const { mutate: mutateCache } = useSWRConfig()
  const { data: posts, error: postsError, isValidating, mutate } = api.info.useInfoGetLatestPosts(postFeedSWRConfig)
  const { recentGames, error: gamesError, mutate: retryGames } = useRecentGames()
  const now = useServerNow()
  const { user } = useUser()
  // Recent events are public. Resolve membership once for the visible live candidates,
  // without starting a detail request or a new polling loop for each event.
  const hasLive = recentGames?.some((game) => getGameStatus(game, now).status === GameStatus.OnGoing)
  const { data: joined, error: membershipError } = api.game.useGameGames(
    { count: 12, membership: GameMembershipFilter.Joined },
    OnceSWRConfig,
    Boolean(user && hasLive)
  )
  const accepted = (id: number) =>
    Boolean(
      user &&
      !membershipError &&
      Array.isArray(joined?.data) &&
      joined.data.some((entry) => entry.id === id && entry.participationStatus === ParticipationStatus.Accepted)
    )
  const eventPriority = (game: NonNullable<typeof recentGames>[number]) => {
    const status = getGameStatus(game, now).status
    return (status === GameStatus.OnGoing ? 0 : status === GameStatus.Coming ? 2 : 4) + (accepted(game.id) ? 0 : 1)
  }
  const showGames = recentGames
    ? [...recentGames].sort((a, b) => eventPriority(a) - eventPriority(b)).slice(0, 5)
    : undefined
  const pinnedPost = Array.isArray(posts) ? posts.find((post) => post.isPinned) : undefined
  const postsLoading = !posts && !postsError
  const gamesLoading = !showGames && !gamesError

  const onTogglePinned = async (post: PostInfoModel, setDisabled: (value: boolean) => void) => {
    setDisabled(true)
    try {
      await api.edit.editUpdatePost(post.id, { isPinned: !post.isPinned })
      await mutate()
      void api.info.mutateInfoGetPosts()
      void invalidatePostPageCaches(mutateCache)
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  usePageTitle()

  const gamesHeading = (
    <Group justify="space-between" align="center" className={classes.sectionHeader}>
      <Title id="recent-games-title" order={2} size="h4">
        {t('interface.home.recent_events')}
      </Title>
      <Anchor component={Link} to="/games" size="sm" fw={600} className={classes.viewAllLink}>
        {t('interface.home.view_all')}
      </Anchor>
    </Group>
  )

  return (
    <WithNavBar withFooter withHeader stickyHeader>
      <Stack gap="md" className={classes.home} data-home-overview>
        <PageHeader
          title={t('common.content.home.title', 'Overview')}
          actions={
            <Box className={classes.shortcuts}>
              <WorkspaceLinks
                label={t('common.workspace.start_here', 'Start here')}
                items={[
                  { to: '/games', icon: mdiFlagCheckered, title: t('interface.navigation.events') },
                  { to: '/teams', icon: mdiAccountGroupOutline, title: t('common.tab.team') },
                  { to: '/guide', icon: mdiBookOpenPageVariantOutline, title: t('interface.home.player_guide') },
                ]}
              />
            </Box>
          }
        />

        {/* The mobile layout can start with a pinned notice or the event.
            Show either section as soon as its own request settles. */}
        {postsLoading && gamesLoading && (
          <div className={classes.loadingOverview}>
            <Skeleton height="var(--app-touch-target)" radius="md" aria-hidden="true" />
            <RecentGameSkeleton featured />
            <Skeleton height="var(--app-touch-target)" radius="md" aria-hidden="true" />
            <PostFeedSkeleton />
          </div>
        )}
        {pinnedPost && (
          <aside className={classes.pinnedNotice} data-home-pinned aria-label={t('interface.home.pinned')}>
            <Icon path={mdiPinOutline} size={0.9} aria-hidden="true" />
            <div>
              <Text size="xs" fw={650} c="dimmed">
                {t('interface.home.pinned')}
              </Text>
              <Anchor component={Link} to={`/posts/${pinnedPost.id}`} fw={650} c="var(--app-accent-surface-text)">
                <span>{pinnedPost.title}</span>
              </Anchor>
            </div>
          </aside>
        )}

        <div className={classes.dashboard}>
          <aside
            className={classes.games}
            aria-labelledby="recent-games-title"
            data-home-recent
            aria-busy={gamesLoading || undefined}
          >
            {gamesHeading}
            {gamesError && (
              <StatusAlert
                mt="sm"
                tone="error"
                title={t('game.content.load_failed', 'Events could not be loaded')}
                action={
                  <RetryButton onRetry={() => retryGames()}>
                    {t('common.button.retry', 'Retry')}
                  </RetryButton>
                }
              />
            )}
            <Stack gap="sm" mt="sm" className={classes.recentList}>
              {showGames === undefined ? (
                !gamesError &&
                Array.from({ length: 3 }).map((_, index) => (
                  <RecentGameSkeleton key={index} featured={index === 0} />
                ))
              ) : showGames.length === 0 ? (
                <Text size="sm" c="dimmed" py="md">
                  {t('common.content.home.no_recent_games', 'No recent games')}
                </Text>
              ) : (
                showGames.map((game, index) => (
                  <RecentGame key={game.id} game={game} featured={index === 0} accepted={accepted(game.id)} />
                ))
              )}
            </Stack>
          </aside>

          <section
            className={classes.feed}
            aria-labelledby="news-feed-title"
            aria-busy={postsLoading || undefined}
          >
            <Group justify="space-between" align="center" className={classes.sectionHeader}>
              <Title id="news-feed-title" order={2} size="h4">
                {t('interface.home.announcements')}
              </Title>
              <Anchor component={Link} to="/posts" size="sm" fw={600} className={classes.viewAllLink}>
                {t('interface.home.view_all')}
              </Anchor>
            </Group>
            {postsError && (
              <StatusAlert
                mt="sm"
                tone="error"
                title={t('common.content.home.news_unavailable', 'Announcements could not be refreshed')}
                action={
                  <RetryButton loading={isValidating} onRetry={() => mutate()}>
                    {t('common.button.retry', 'Retry')}
                  </RetryButton>
                }
              >
                <Text size="sm">{t('common.content.home.retry_hint', 'Check your connection and try again.')}</Text>
              </StatusAlert>
            )}
            <Stack gap={0}>
              {!Array.isArray(posts) ? (
                !postsError && <PostFeedSkeleton />
              ) : posts.length === 0 ? (
                <Empty title={t('post.content.empty_title', 'No announcements yet')} />
              ) : (
                posts.map((post) => (
                  <PostCard key={post.id} post={post} layout="feed" headingOrder={3} onTogglePinned={onTogglePinned} />
                ))
              )}
            </Stack>
          </section>
        </div>
      </Stack>
    </WithNavBar>
  )
}

export default Home
