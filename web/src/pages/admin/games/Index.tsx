import {
  ActionIcon,
  Avatar,
  Badge,
  Box,
  Button,
  Card,
  Divider,
  FileButton,
  Group,
  Paper,
  Progress,
  SimpleGrid,
  Stack,
  Switch,
  Table,
  Text,
  UnstyledButton,
  VisuallyHidden,
  alpha,
  useMantineTheme,
} from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import {
  mdiCheck,
  mdiContentDuplicate,
  mdiDatabaseImportOutline,
  mdiOpenInNew,
  mdiPencilOutline,
  mdiPlus,
  mdiUpload,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'
import { Empty } from '@Components/Empty'
import { GameColorMap } from '@Components/GameCard'
import { RequestError } from '@Components/RequestError'
import { AdminPage } from '@Components/admin/AdminPage'
import { CloneGameModal } from '@Components/admin/CloneGameModal'
import { DirectoryPager } from '@Components/admin/DirectoryControls'
import { GameCreateModal } from '@Components/admin/GameCreateModal'
import { SampleGameButton } from '@Components/admin/SampleGameButton'
import { LoadingState } from '@Components/ui/LoadingState'
import { TableViewport } from '@Components/ui/TableViewport'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { useServerNow } from '@Utils/ServerClock'
import { showErrorMsg } from '@Utils/Shared'
import { useIsMobile } from '@Utils/ThemeOverride'
import { getGameStatus, useGameTimingSWRConfig } from '@Hooks/useGame'
import { useUser } from '@Hooks/useUser'
import { isPlatformAdmin } from '@Utils/AccountRoles'
import api, { GameInfoModel } from '@Api'
import classes from '@Styles/AdminDirectory.module.css'
import misc from '@Styles/Misc.module.css'
import tableClasses from '@Styles/Table.module.css'
import uploadClasses from '@Styles/Upload.module.css'
import mobileClasses from '../AdminMobileList.module.css'
import { buildGameInfoUpdatePayload, type GameInfoSaveOperation, prepareGameInfoSave } from './[id]/gameInfoDraft'

const ITEM_COUNT_PER_PAGE = 15

const Games: FC = () => {
  const [page, setPage] = useState(1)
  const [knownTotal, setKnownTotal] = useState(0)
  const [createOpened, setCreateOpened] = useState(false)
  const [cloneTarget, setCloneTarget] = useState<GameInfoModel | null>(null)
  const [disabled, setDisabled] = useState(false)
  const [progress, setProgress] = useState(0)
  const [dataProgress, setDataProgress] = useState(0)
  const visibilityOperations = useRef(new Map<number, GameInfoSaveOperation>())
  const { user } = useUser()

  const navigate = useNavigate()
  const { t } = useTranslation()
  const now = useServerNow()
  const theme = useMantineTheme()
  const isNarrow = useIsMobile(480)
  const timingConfig = useGameTimingSWRConfig()
  const {
    data: gamePage,
    error: gamesError,
    isValidating,
    mutate: mutateGames,
  } = api.edit.useEditGetGames(
    {
      count: ITEM_COUNT_PER_PAGE,
      skip: (page - 1) * ITEM_COUNT_PER_PAGE,
    },
    {
      ...timingConfig,
      // These rows own hide, clone, and edit controls. Never retain rows from
      // the previous serialized pagination key while this page is loading.
      keepPreviousData: false,
    }
  )
  const games = gamePage?.data
  // Keep navigation available on failed page changes without keeping old row actions.
  const total = gamePage?.total ?? knownTotal
  const pages = Math.max(1, Math.ceil(total / ITEM_COUNT_PER_PAGE))
  const current = Math.min(total, (page - 1) * ITEM_COUNT_PER_PAGE + (games?.length ?? 0))

  useEffect(() => {
    if (!gamePage) return
    setKnownTotal(total)
    if (page > pages) setPage(pages)
  }, [gamePage, page, pages, total])

  const onToggleHidden = async (game: GameInfoModel) => {
    if (!game.id) return
    setDisabled(true)

    try {
      const payload = buildGameInfoUpdatePayload(
        { ...game, hidden: !game.hidden },
        {
          start: game.start,
          end: game.end,
          freeze: game.freeze ?? null,
          writeupDeadline: game.writeupDeadline ?? game.end,
        },
        false
      )
      const prepared = prepareGameInfoSave(payload, visibilityOperations.current.get(game.id) ?? null)
      visibilityOperations.current.set(game.id, prepared.operation)
      await api.edit.editUpdateGame(game.id, prepared.payload)
      visibilityOperations.current.delete(game.id)
      await mutateGames(
        (currentPage) =>
          currentPage
            ? {
                ...currentPage,
                data: currentPage.data.map((item) => (item.id === game.id ? { ...item, hidden: !item.hidden } : item)),
              }
            : currentPage,
        { revalidate: false }
      )
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  const onImportGame = async (file: File | null) => {
    if (!file) return

    setProgress(0)
    setDisabled(true)

    try {
      const res = await api.edit.editImportGame(
        { file },
        {
          onUploadProgress: (e) => {
            setProgress((e.loaded / (e.total ?? 1)) * 100)
          },
        }
      )

      setProgress(0)
      setDisabled(false)

      if (res.data) {
        await mutateGames()

        // Navigate to the imported game
        navigate(`/admin/games/${res.data}/info`)
      }
    } catch (err) {
      showErrorMsg(err, t)
      setProgress(0)
      setDisabled(false)
    }
  }

  const onImportGameData = async (file: File | null) => {
    if (!file) return

    setDataProgress(0)
    setDisabled(true)

    try {
      const res = await api.edit.editImportGameData(
        { file },
        {
          onUploadProgress: (e) => {
            setDataProgress((e.loaded / (e.total ?? 1)) * 100)
          },
        }
      )

      setDataProgress(0)
      setDisabled(false)

      const result = res.data
      if (result) {
        await mutateGames()

        showNotification({
          color: 'teal',
          title: result.title,
          message: t('admin.notification.games.import_data.success', {
            rows: result.tables.reduce((sum, table) => (table.restored ? sum + table.rows : sum), 0),
            teamsCreated: result.teams.created,
            teamsMatched: result.teams.matched,
            usersCreated: result.users.created,
            usersMatched: result.users.matched,
          }),
          icon: <Icon path={mdiCheck} size={1} />,
        })

        // Navigate to the restored hidden game
        navigate(`/admin/games/${result.gameId}/info`)
      }
    } catch (err) {
      showErrorMsg(err, t)
      setDataProgress(0)
      setDisabled(false)
    }
  }

  return (
    <AdminPage
      headerActions={
        isPlatformAdmin(user?.role) && (
          <Button
            color={ACTION_COLORS.positive}
            leftSection={<Icon path={mdiPlus} size={0.9} aria-hidden="true" />}
            onClick={() => setCreateOpened(true)}
          >
            {t('admin.button.games.new')}
          </Button>
        )
      }
      headProps={{ justify: 'space-between' }}
      head={
        <>
          {isPlatformAdmin(user?.role) && (
            <Group
              gap="sm"
              wrap="wrap"
              maw="100%"
              w={{ base: '100%', sm: 'auto' }}
              style={isNarrow ? { flexDirection: 'column', alignItems: 'stretch' } : { flexShrink: 0 }}
            >
              <SampleGameButton />
              <FileButton onChange={onImportGame} accept="application/zip">
                {(props) => (
                  <Button
                    {...props}
                    leftSection={<Icon path={mdiUpload} size={1} />}
                    className={uploadClasses.button}
                    disabled={disabled}
                    variant="default"
                    h={44}
                    w={isNarrow ? '100%' : undefined}
                  >
                    <div className={uploadClasses.label}>
                      {progress !== 0 ? t('admin.notification.games.import.importing') : t('admin.button.games.import')}
                    </div>
                    {progress !== 0 && (
                      <Progress
                        value={progress}
                        aria-label={t('admin.button.games.import')}
                        className={uploadClasses.progress}
                        color={alpha(theme.colors[theme.primaryColor][2], 0.35)}
                        radius="sm"
                      />
                    )}
                  </Button>
                )}
              </FileButton>
              <FileButton onChange={onImportGameData} accept="application/zip">
                {(props) => (
                  <Button
                    {...props}
                    leftSection={<Icon path={mdiDatabaseImportOutline} size={1} />}
                    className={uploadClasses.button}
                    disabled={disabled}
                    variant="default"
                    h={44}
                    w={isNarrow ? '100%' : undefined}
                  >
                    <div className={uploadClasses.label}>
                      {dataProgress !== 0
                        ? t('admin.notification.games.import_data.importing')
                        : t('admin.button.games.import_data')}
                    </div>
                    {dataProgress !== 0 && (
                      <Progress
                        value={dataProgress}
                        aria-label={t('admin.button.games.import_data')}
                        className={uploadClasses.progress}
                        color={alpha(theme.colors[theme.primaryColor][2], 0.35)}
                        radius="sm"
                      />
                    )}
                  </Button>
                )}
              </FileButton>
            </Group>
          )}
          <DirectoryPager
            name="games"
            count={games?.length}
            current={current}
            total={total}
            loading={isValidating}
            page={page}
            pages={pages}
            onChange={setPage}
          />
        </>
      }
    >
      {gamesError != null && (
        <RequestError
          name={t('admin.content.games.table_caption', 'Games')}
          stale={Boolean(gamePage)}
          retrying={isValidating}
          onRetry={() => mutateGames()}
        />
      )}
      {!gamePage && !gamesError && <LoadingState height="8rem" />}
      {games?.length === 0 && !gamesError && <Empty title={t('common.workspace.no_events', 'No events yet')} />}
      {/* Paper sets display: block, which overrides the browser's hidden style. */}
      <Paper className={classes.results} w="100%" display={games?.length ? undefined : 'none'}>
        <Box visibleFrom="lg">
          <TableViewport
            label={t('admin.content.games.table_caption', 'Games')}
            className={classes.table}
          >
            <Table className={tableClasses.table}>
              <Table.Caption className="app-sr-only">{t('admin.content.games.table_caption', 'Games')}</Table.Caption>
              <Table.Thead>
                <Table.Tr>
                  <Table.Th scope="col" miw="1.8rem">
                    {t('admin.label.games.hide')}
                  </Table.Th>
                  <Table.Th scope="col">{t('common.label.game')}</Table.Th>
                  <Table.Th scope="col">{t('common.label.time')}</Table.Th>
                  <Table.Th scope="col">{t('admin.label.games.summary')}</Table.Th>
                  <Table.Th scope="col">
                    <span className="app-sr-only">{t('common.label.action', 'Actions')}</span>
                  </Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody>
                {games &&
                  games.map((game) => {
                    const { startTime, endTime, status } = getGameStatus(game, now)
                    const color = GameColorMap.get(status)

                    return (
                      <Table.Tr key={game.id}>
                        <Table.Td>
                          <Switch
                            disabled={disabled}
                            checked={game.hidden}
                            aria-label={t('admin.label.games.toggle_hidden', 'Toggle visibility for {{name}}', {
                              name: game.title,
                            })}
                            onChange={() => onToggleHidden(game)}
                          />
                        </Table.Td>
                        <Table.Td>
                          <Group wrap="nowrap" justify="space-between">
                            <UnstyledButton component={Link} to={`/games/${game.id}`} className={misc.cPointer}>
                              <Group wrap="nowrap" justify="left">
                                <Avatar imageProps={{ loading: 'lazy' }} alt="" src={game.poster} radius="md">
                                  {game.title?.slice(0, 1)}
                                </Avatar>
                                <Text fw="bold" lineClamp={2} maw="18rem" title={game.title}>
                                  {game.title}
                                </Text>
                              </Group>
                            </UnstyledButton>
                            <Badge variant="light" color={color}>{status}</Badge>
                          </Group>
                        </Table.Td>
                        <Table.Td>
                          <Stack gap={1} miw="10.5rem">
                            <Text
                              component="time"
                              dateTime={startTime.toISOString()}
                              size="xs"
                              ff="monospace"
                              title={startTime.format('YYYY-MM-DD HH:mm')}
                            >
                              {dayjs(startTime).format('YYYY-MM-DD HH:mm')}
                            </Text>
                            <Text
                              component="time"
                              dateTime={endTime.toISOString()}
                              size="xs"
                              ff="monospace"
                              c="dimmed"
                              title={endTime.format('YYYY-MM-DD HH:mm')}
                            >
                              → {dayjs(endTime).format('YYYY-MM-DD HH:mm')}
                            </Text>
                          </Stack>
                        </Table.Td>
                        <Table.Td>
                          <Text size="sm" lineClamp={2} maw="20rem" title={game.summary}>
                            {game.summary}
                          </Text>
                        </Table.Td>
                        <Table.Td>
                          <Group justify="right" gap="xs" wrap="nowrap">
                            {isPlatformAdmin(user?.role) && (
                              <ActionIcon
                                color={ACTION_COLORS.neutral}
                                title={t('admin.button.games.clone_short', 'Clone')}
                                aria-label={t('admin.button.games.clone', 'Clone {{name}}', { name: game.title })}
                                onClick={() => setCloneTarget(game)}
                              >
                                <Icon path={mdiContentDuplicate} size={1} />
                              </ActionIcon>
                            )}
                            <Button
                              component={Link}
                              variant="default"
                              size="xs"
                              leftSection={<Icon path={mdiPencilOutline} size={0.8} aria-hidden="true" />}
                              to={`/admin/games/${game.id}/info`}
                              aria-label={t('admin.button.games.edit', 'Edit {{name}}', { name: game.title })}
                            >
                              {t('admin.button.games.edit_short', 'Edit game')}
                            </Button>
                          </Group>
                        </Table.Td>
                      </Table.Tr>
                    )
                  })}
              </Table.Tbody>
            </Table>
          </TableViewport>
        </Box>
        <SimpleGrid hiddenFrom="lg" cols={{ base: 1, sm: 2 }} spacing="sm" className={mobileClasses.mobileList}>
          {games?.map((game) => {
            const { startTime, endTime, status } = getGameStatus(game, now)
            const color = GameColorMap.get(status)
            const gameHeadingId = `mobile-game-${game.id}`
            const gameTitle = game.title || t('common.label.game')

            return (
              <Card
                component="article"
                key={game.id}
                withBorder
                radius="lg"
                p="md"
                className={mobileClasses.card}
                aria-labelledby={gameHeadingId}
              >
                <Stack gap="md">
                  <Group wrap="nowrap" align="center" gap="sm">
                    <Avatar imageProps={{ loading: 'lazy' }} alt="" src={game.poster} radius="md" size={52}>
                      {gameTitle.slice(0, 1)}
                    </Avatar>
                    <Stack gap={2} className={mobileClasses.identity}>
                      <UnstyledButton component={Link} to={`/games/${game.id}`} className={mobileClasses.publicLink}>
                        <Group wrap="nowrap" gap={6} w="100%">
                          <Text
                            component="h2"
                            id={gameHeadingId}
                            size="sm"
                            fw={750}
                            className={mobileClasses.recordTitle}
                            title={gameTitle}
                          >
                            {gameTitle}
                          </Text>
                          <Icon path={mdiOpenInNew} size={0.7} aria-hidden="true" />
                        </Group>
                      </UnstyledButton>
                      <Group gap={6} wrap="nowrap">
                        <Text className={mobileClasses.detailLabel}>{t('common.label.status')}</Text>
                        <Badge size="sm" variant="light" color={color}>
                          {status}
                        </Badge>
                      </Group>
                    </Stack>
                  </Group>

                  <Group className={mobileClasses.stateRow} justify="space-between" wrap="nowrap">
                    <Stack gap={1}>
                      <Text className={mobileClasses.detailLabel}>
                        {t('admin.label.games.visibility', 'Visibility')}
                      </Text>
                      <Text size="sm" fw={650}>
                        {game.hidden
                          ? t('admin.label.games.hidden_state', 'Unlisted · accessible by link')
                          : t('admin.label.games.visible_state', 'Listed publicly')}
                      </Text>
                    </Stack>
                    <Switch
                      h={44}
                      size="md"
                      disabled={disabled}
                      checked={game.hidden}
                      aria-label={t('admin.label.games.toggle_hidden', 'Toggle visibility for {{name}}', {
                        name: gameTitle,
                      })}
                      onChange={() => onToggleHidden(game)}
                    />
                  </Group>

                  <Box component="dl" className={mobileClasses.details}>
                    <Box component="div" className={mobileClasses.detail}>
                      <Text component="dt" className={mobileClasses.detailLabel}>
                        {t('admin.label.games.starts', 'Starts')}
                      </Text>
                      <Text component="dd" size="sm" ff="monospace" className={mobileClasses.detailValue}>
                        {dayjs(startTime).format('YYYY-MM-DD HH:mm')}
                      </Text>
                    </Box>
                    <Box component="div" className={mobileClasses.detail}>
                      <Text component="dt" className={mobileClasses.detailLabel}>
                        {t('admin.label.games.ends', 'Ends')}
                      </Text>
                      <Text component="dd" size="sm" ff="monospace" className={mobileClasses.detailValue}>
                        {dayjs(endTime).format('YYYY-MM-DD HH:mm')}
                      </Text>
                    </Box>
                    <Box component="div" className={[mobileClasses.detail, mobileClasses.detailWide].join(' ')}>
                      <Text component="dt" className={mobileClasses.detailLabel}>
                        {t('admin.label.games.summary')}
                      </Text>
                      <Text component="dd" size="sm" className={mobileClasses.detailValue}>
                        {game.summary || '—'}
                      </Text>
                    </Box>
                  </Box>

                  <Divider />
                  <Box
                    component="section"
                    aria-label={t('admin.button.games.actions_for', 'Actions for {{name}}', { name: gameTitle })}
                    className={mobileClasses.gameActions}
                  >
                    {isPlatformAdmin(user?.role) && (
                      <Button
                        h={44}
                        variant="subtle"
                        color={ACTION_COLORS.neutral}
                        leftSection={<Icon path={mdiContentDuplicate} size={0.85} />}
                        aria-label={t('admin.button.games.clone', 'Clone {{name}}', { name: gameTitle })}
                        onClick={() => setCloneTarget(game)}
                      >
                        {t('admin.button.games.clone_short', 'Clone')}
                      </Button>
                    )}
                    <Button
                      component={Link}
                      variant="default"
                      to={`/admin/games/${game.id}/info`}
                      h={44}
                      leftSection={<Icon path={mdiPencilOutline} size={0.85} />}
                    >
                      {t('admin.button.games.edit_short', 'Edit game')}
                      <VisuallyHidden> {gameTitle}</VisuallyHidden>
                    </Button>
                  </Box>
                </Stack>
              </Card>
            )
          })}
        </SimpleGrid>
      </Paper>
      <GameCreateModal
        opened={createOpened}
        onClose={() => setCreateOpened(false)}
        onAddGame={() => void mutateGames()}
      />
      <CloneGameModal game={cloneTarget} opened={!!cloneTarget} onClose={() => setCloneTarget(null)} />
    </AdminPage>
  )
}

export default Games
