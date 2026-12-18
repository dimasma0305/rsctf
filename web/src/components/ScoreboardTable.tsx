import {
  alpha,
  Avatar,
  Box,
  Button,
  Center,
  Grid,
  Group,
  LoadingOverlay,
  Paper,
  Select,
  Stack,
  Table,
  Text,
  Tooltip,
  UnstyledButton,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import { mdiAccountGroup, mdiCrosshairsGps, mdiFlagOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import cx from 'clsx'
import dayjs from 'dayjs'
import React, { FC, useEffect, useState, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { ScoreboardItemModal } from '@Components/ScoreboardItemModal'
import { ScoreboardEmptyMessage, ScoreboardPagination } from '@Components/ScoreboardPagination'
import { ScrollingText } from '@Components/ScrollingText'
import { LoadingState } from '@Components/ui/LoadingState'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { flagProgressText } from '@Utils/FlagProgress'
import { useLanguage } from '@Utils/I18n'
import type { ScoreboardPaging } from '@Utils/ScoreboardPage'
import {
  BloodBonus,
  BloodsTypes,
  useChallengeCategoryLabelMap,
  SubmissionTypeIconMap,
  useBonusLabels,
  PartialIconProps,
} from '@Utils/Shared'
import { filterJeopardyChallenges } from '@Utils/scoreboard'
import { useGame } from '@Hooks/useGame'
import { useScoreboardSelection } from '@Hooks/useScoreboardSelection'
import { ChallengeInfo, ChallengeCategory, ScoreboardItem, ScoreboardModel, SubmissionType } from '@Api'
import misc from '@Styles/Misc.module.css'
import classes from '@Styles/ScoreboardTable.module.css'

const Widths = [60, 60, 175, 60, 70, 60]

/** Pinned columns: overall rank, division rank, team, solved, score. */
type PinnedColumn = { index: number; width: number; left: number }
// The division-rank column only differs from the overall rank when the event has divisions.
const pinnedColumns = (showDivisionRank: boolean): PinnedColumn[] => {
  let left = 0
  return [0, 1, 2, 3, 4]
    .filter((index) => showDivisionRank || index !== 1)
    .map((index) => {
      const column = { index, width: Widths[index], left }
      left += Widths[index]
      return column
    })
}

const TableHeader = React.memo(
  ({ table, columns }: { table: Record<string, ChallengeInfo[]>; columns: PinnedColumn[] }) => {
    const theme = useMantineTheme()
    const { colorScheme } = useMantineColorScheme()
    const { t } = useTranslation()
    const challengeCategoryLabelMap = useChallengeCategoryLabelMap()

    const hiddenCol = columns.map(({ index, left, width }) => (
      <Table.Td
        key={index}
        aria-hidden="true"
        className={classes.left}
        style={{
          left,
          width,
          minWidth: width,
          maxWidth: width,
        }}
      >
        &nbsp;
      </Table.Td>
    ))

    return (
      <Table.Thead className={classes.thead}>
        <Table.Tr className={misc.noBorder}>
          {hiddenCol}
          {Object.keys(table).map((key) => {
            const cate = challengeCategoryLabelMap.get(key as ChallengeCategory)!
            return (
              <Table.Th
                key={key}
                colSpan={table[key].length}
                scope="colgroup"
                h="3rem"
                style={{
                  backgroundColor: alpha(
                    theme.colors[cate.color][colorScheme === 'dark' ? 8 : 6],
                    colorScheme === 'dark' ? 0.15 : 0.2
                  ),
                }}
              >
                <Group gap={4} wrap="nowrap" justify="center" w="100%">
                  <Icon path={cate.icon} size={1} color={theme.colors[cate.color][colorScheme === 'dark' ? 8 : 6]} />
                  <Text c="var(--app-text-primary)" className={classes.text} ff="text" fz="sm">
                    {key}
                  </Text>
                </Group>
              </Table.Th>
            )
          })}
        </Table.Tr>
        {/* Challenge Name */}
        <Table.Tr>
          {hiddenCol}
          {Object.keys(table).map((key) =>
            table[key].map((item) => (
              <Table.Th key={item.id} scope="col">
                {item.title}
              </Table.Th>
            ))
          )}
        </Table.Tr>
        {/* Headers & Score */}
        <Table.Tr>
          {columns.map(({ index, left }) => (
            <Table.Th key={index} scope="col" className={cx(classes.left, classes.header)} style={{ left }}>
              {
                [
                  columns.length === 5
                    ? t('game.label.score_table.rank_total')
                    : t('game.label.score_table.rank', 'Rank'),
                  t('game.label.score_table.rank_division'),
                  t('common.label.team'),
                  t('game.label.score_table.solved_count'),
                  t('game.label.score_table.score_total'),
                ][index]
              }
            </Table.Th>
          ))}
          {Object.keys(table).map((key) =>
            table[key].map((item) => (
              <Table.Th key={item.id} scope="col" className={classes.mono}>
                {item.score}
              </Table.Th>
            ))
          )}
        </Table.Tr>
      </Table.Thead>
    )
  }
)

const TableRow: FC<{
  item: ScoreboardItem
  allRank: boolean
  tableRank: number
  onOpenDetail: () => void
  iconMap: Map<SubmissionType, PartialIconProps | undefined>
  challenges?: Record<string, ChallengeInfo[]>
  highlighted?: boolean
  columns: PinnedColumn[]
}> = React.memo(({ item, challenges, onOpenDetail, iconMap, tableRank, allRank, highlighted, columns }) => {
  const { t } = useTranslation()
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()
  const solved = item.solvedChallenges
  const theme = useMantineTheme()
  const { colorScheme } = useMantineColorScheme()
  const { locale } = useLanguage()
  const zeroScoreIcon = useMemo(() => {
    const normalIcon = iconMap.get(SubmissionType.Normal)
    const color = colorScheme === 'dark' ? theme.colors.gray[4] : theme.colors.gray[6]

    return {
      path: mdiFlagOutline,
      size: normalIcon?.size ?? 1,
      color,
    }
  }, [iconMap, theme, colorScheme])

  const leftOf = (index: number) => columns.find((column) => column.index === index)?.left ?? 0
  const showDivisionRank = columns.some((column) => column.index === 1)

  const totalScore = useMemo(() => {
    return solved?.reduce((acc, cur) => acc + (cur?.score ?? 0), 0) ?? 0
  }, [solved])

  return (
    <Table.Tr
      data-team-name={item.name ?? ''}
      style={
        highlighted
          ? {
              outline: `2px solid ${theme.colors[theme.primaryColor][4]}`,
              outlineOffset: -2,
              background: alpha(theme.colors[theme.primaryColor][4], 0.12),
              transition: 'background .3s ease, outline .3s ease',
            }
          : undefined
      }
    >
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: leftOf(0) }}>
        {item.rank || '-'}
      </Table.Td>
      {showDivisionRank && (
        <Table.Td className={cx(classes.mono, classes.left)} style={{ left: leftOf(1) }}>
          {allRank ? item.rank : (item.divisionRank ?? tableRank)}
        </Table.Td>
      )}
      <Table.Th scope="row" className={classes.left} style={{ left: leftOf(2) }}>
        <UnstyledButton
          onClick={onOpenDetail}
          title={t('game.label.score_table.open_team_detail', {
            defaultValue: 'Open details for {{team}}',
            team: item.name || '',
          })}
          className={classes.teamDetailButton}
        >
          <Group justify="left" gap={5} wrap="nowrap" maw={Widths[2] - 10}>
            <Avatar
              imageProps={{ loading: 'lazy' }}
              alt=""
              aria-hidden="true"
              src={item.avatar}
              radius="xl"
              size={30}
              color={theme.primaryColor}
            >
              {item.name?.slice(0, 1) ?? 'T'}
            </Avatar>
            <Stack gap={0} justify="center" w={Widths[2] - 45}>
              <ScrollingText size="sm" text={item.name || ''} />
            </Stack>
          </Group>
        </UnstyledButton>
      </Table.Th>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: leftOf(3) }}>
        {item.solvedCount}
      </Table.Td>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: leftOf(4) }}>
        {totalScore}
      </Table.Td>
      {challenges &&
        Object.keys(challenges).map((key) =>
          challenges[key].map((item) => {
            const chal = solved?.find((c) => c.id === item.id)
            const isZeroScore = chal && chal.type === SubmissionType.Normal && (chal.score ?? 0) === 0
            const icon = isZeroScore ? zeroScoreIcon : iconMap.get(chal?.type ?? SubmissionType.Unaccepted)

            if (!icon) return <Table.Td key={item.id} className={classes.mono} />

            const cate = challengeCategoryLabelMap.get(item.category as ChallengeCategory)!

            return (
              <Table.Td key={item.id} className={classes.mono}>
                <Tooltip
                  transitionProps={{ transition: 'pop' }}
                  label={
                    <Stack align="flex-start" gap={0} maw="20rem">
                      <Text lineClamp={3} fz="xs" className={classes.text}>
                        {item.title}
                      </Text>
                      <Text c={cate.color} fz="xs" className={cx(classes.text, classes.mono)}>
                        + {chal?.score} pts
                      </Text>
                      <Text c="dimmed" fz="xs" className={cx(classes.text, classes.mono)}>
                        # {dayjs(chal?.time).locale(locale).format('L LTS')}
                      </Text>
                    </Stack>
                  }
                >
                  <Center>
                    {flagProgressText(chal?.flagProgress) && (
                      <Text size="xs" mr="xs">
                        {flagProgressText(chal?.flagProgress)}
                      </Text>
                    )}
                    <Icon {...icon} />
                  </Center>
                </Tooltip>
              </Table.Td>
            )
          })
        )}
    </Table.Tr>
  )
})

export interface ScoreboardProps {
  paging: ScoreboardPaging
  divisionId: number | null
  setDivisionId: (div: number | null) => void
  scoreboard: ScoreboardModel | undefined
  error: unknown
}

export const ScoreboardTable: FC<ScoreboardProps> = ({ divisionId, setDivisionId, scoreboard, error, paging }) => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { iconMap } = SubmissionTypeIconMap(1)
  const { page: activePage, setPage, keyword, setKeyword } = paging
  const [bloodBonus, setBloodBonus] = useState(BloodBonus.default)

  // A&D / KotH challenges live on their own boards — keep them out of the jeopardy
  // columns (the shared payload includes them so the challenge list still works).
  const jeopardyChallenges = useMemo(() => filterJeopardyChallenges(scoreboard?.challenges), [scoreboard?.challenges])
  const { game } = useGame(numId)
  const myTeamName = game?.teamName ?? null
  // When a "find my team" click lands on a row we highlight it for 2.5s.
  const [highlightedTeam, setHighlightedTeam] = useState<string | null>(null)
  const { currentItem, selectItem, clearSelection } = useScoreboardSelection(numId, scoreboard?.items)
  const [itemDetailOpened, setItemDetailOpened] = useState(false)
  const divisionMap = useMemo(() => {
    const map = new Map<number, string>()
    scoreboard?.divisions?.forEach((div) => {
      map.set(div.id, div.name.trim())
    })
    return map
  }, [scoreboard?.divisions])

  const divisionOptions = useMemo(
    () =>
      (scoreboard?.divisions ?? []).map((div) => ({
        value: div.id.toString(),
        label: div.name.trim(),
      })),
    [scoreboard?.divisions]
  )

  const selectValue = useMemo(() => (divisionId === null ? 'all' : divisionId.toString()), [divisionId])

  useEffect(() => {
    if (divisionId !== null && !divisionMap.has(divisionId)) {
      setDivisionId(null)
    }
  }, [divisionMap, divisionId, setDivisionId])

  useEffect(() => {
    setHighlightedTeam(null)
    clearSelection()
    setItemDetailOpened(false)
  }, [id, clearSelection])

  const base = paging.skip
  const currentItems = scoreboard?.items

  useEffect(() => {
    if (!highlightedTeam || !scoreboard?.items?.some((item) => item.name === highlightedTeam)) return
    const frame = requestAnimationFrame(() => {
      document.querySelector(`[data-team-name="${CSS.escape(highlightedTeam)}"]`)?.scrollIntoView({
        behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth',
        block: 'center',
      })
    })
    const timer = setTimeout(() => setHighlightedTeam(null), 2500)
    return () => {
      cancelAnimationFrame(frame)
      clearTimeout(timer)
    }
  }, [highlightedTeam, scoreboard?.items])

  const { t } = useTranslation()

  useEffect(() => {
    if (scoreboard) {
      setBloodBonus(new BloodBonus(scoreboard.bloodBonus))
    }
  }, [scoreboard])

  const bloodData = useBonusLabels(bloodBonus)
  const hasDivisionFilter = divisionOptions.length > 0
  const columns = useMemo(() => pinnedColumns(hasDivisionFilter), [hasDivisionFilter])

  if (error && !scoreboard) {
    return (
      <StatusAlert tone="error">
        {t('game.content.scoreboard.load_error', 'The scoreboard could not be loaded for this event.')}
      </StatusAlert>
    )
  }

  if (!scoreboard) {
    return <LoadingState label={t('common.content.loading', 'Loading')} />
  }

  return (
    <Paper shadow="md" p="md">
      <Stack gap="xs">
        <Grid>
          <Grid.Col span={3}>
            <Select
              aria-label={t('game.content.scoreboard.filter_division', 'Filter scoreboard by division')}
              defaultValue="all"
              data={[{ value: 'all', label: t('game.label.score_table.all_teams') }, ...divisionOptions]}
              value={selectValue}
              readOnly={!hasDivisionFilter}
              onChange={(div) => {
                if (!div || div === 'all') {
                  setDivisionId(null)
                } else {
                  const parsed = Number(div)
                  setDivisionId(Number.isNaN(parsed) ? null : parsed)
                }
                setPage(1)
              }}
              leftSection={<Icon path={mdiAccountGroup} size={1} />}
              styles={{ input: { minHeight: 44 } }}
            />
          </Grid.Col>
          <Grid.Col span={4}>
            {myTeamName && (
              <Button
                variant="default"
                h={44}
                leftSection={<Icon path={mdiCrosshairsGps} size={0.9} />}
                onClick={() => {
                  paging.findTeam(myTeamName)
                  setHighlightedTeam(myTeamName)
                }}
              >
                {t('game.button.find_my_team')}
              </Button>
            )}
          </Grid.Col>
          <Grid.Col span={2} />
          <Grid.Col span={3}>
            <SearchInput
              label={t('game.placeholder.search_team')}
              value={keyword}
              onChange={setKeyword}
              styles={{ input: { minHeight: 44 } }}
            />
          </Grid.Col>
        </Grid>
        {!!error && (
          <StatusAlert tone="error">
            {t(
              'game.content.scoreboard.refresh_error',
              'The scoreboard could not be refreshed. Previous results are shown.'
            )}
          </StatusAlert>
        )}
        <Box className={classes.legend}>
          <Stack gap="xs">
            <Group gap="lg" wrap="wrap">
              {BloodsTypes.map((type) => (
                <Group key={type} justify="left" gap={4}>
                  <Icon {...iconMap.get(type)!} aria-hidden="true" />
                  <Text size="sm">
                    {bloodData.get(type)?.name}
                    {bloodBonus.getBonusNum(type) > 0 && (
                      <Text span size="sm" fw={600} ml={4} c="var(--app-accent-text)">
                        {bloodData.get(type)?.descr}
                      </Text>
                    )}
                  </Text>
                </Group>
              ))}
            </Group>
            <Text size="sm" c="dimmed">
              {t('game.content.scoreboard_note')}
            </Text>
          </Stack>
        </Box>
        <Box pos="relative" aria-busy={paging.pending}>
          <LoadingOverlay
            visible={paging.pending}
            loaderProps={{ role: 'status', 'aria-label': t('common.content.loading', 'Loading') }}
          />
          <Table.ScrollContainer
            minWidth="100%"
            scrollAreaProps={{
              viewportProps: {
                tabIndex: 0,
                role: 'region',
                'aria-label': t(
                  'game.label.score_table.scroll_region',
                  'Scrollable team rankings and challenge scores'
                ),
              },
            }}
          >
            <Table
              className={classes.table}
              aria-label={t('game.label.score_table.caption', 'Team rankings and challenge scores')}
            >
              <TableHeader table={jeopardyChallenges ?? {}} columns={columns} />
              <Table.Tbody>
                {scoreboard &&
                  currentItems?.map((item, idx) => (
                    <TableRow
                      key={base + idx}
                      allRank={divisionId === null}
                      tableRank={base + idx + 1}
                      item={item}
                      onOpenDetail={() => {
                        if (typeof item.id !== 'number') return
                        selectItem(item)
                        setItemDetailOpened(true)
                      }}
                      challenges={jeopardyChallenges}
                      iconMap={iconMap}
                      highlighted={highlightedTeam === item.name}
                      columns={columns}
                    />
                  ))}
              </Table.Tbody>
            </Table>
          </Table.ScrollContainer>
          {scoreboard && paging.total === 0 && (
            <Center mih="6rem">
              <Text size="sm" c="dimmed">
                <ScoreboardEmptyMessage keyword={keyword} division={divisionId !== null} />
              </Text>
            </Center>
          )}
        </Box>
        <Group justify="space-between">
          <Text size="sm" c="dimmed">
            {t('game.content.scoreboard_tip')}
          </Text>
          <ScoreboardPagination
            disabled={paging.pending}
            value={activePage}
            onChange={setPage}
            total={Math.ceil(paging.total / paging.count)}
            boundaries={2}
          />
        </Group>
      </Stack>
      <ScoreboardItemModal
        scoreboard={scoreboard}
        divisionMap={divisionMap}
        bloodBonusMap={bloodData}
        opened={itemDetailOpened && currentItem !== null}
        withCloseButton
        size="45rem"
        onClose={() => {
          setItemDetailOpened(false)
          clearSelection()
        }}
        item={currentItem}
      />
    </Paper>
  )
}
