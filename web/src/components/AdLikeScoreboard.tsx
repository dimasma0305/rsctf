import {
  alpha,
  Avatar,
  Box,
  Button,
  Grid,
  Group,
  type MantineTheme,
  Select,
  Stack,
  Table,
  Text,
  Tooltip,
  UnstyledButton,
  useMantineColorScheme,
  useMantineTheme,
  VisuallyHidden,
} from '@mantine/core'
import { useDebouncedValue } from '@mantine/hooks'
import { mdiAccountGroup, mdiClockOutline, mdiCrosshairsGps } from '@mdi/js'
import { Icon } from '@mdi/react'
import cx from 'clsx'
import { CSSProperties, FC, ReactNode, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ScrollingText } from '@Components/ScrollingText'
import { SearchInput } from '@Components/ui/SearchInput'
import { adRoundSecondsRemaining } from '@Utils/adState'
import { useServerNow } from '@Utils/ServerClock'
import { useChallengeCategoryLabelMap } from '@Utils/Shared'
import { ChallengeCategory } from '@Api'
import misc from '@Styles/Misc.module.css'
import classes from '@Styles/ScoreboardTable.module.css'

/**
 * Shared scaffolding for the two "A&D-like" boards — AdScoreboardTable and
 * KothScoreboardTable. They render the same Paper / toolbar / pinned-left
 * columns / colored category tier / highlight / footer-pagination. Both use
 * four per-service or per-hill metric columns, which each board keeps inline.
 * The jeopardy ScoreboardTable is NOT
 * shared here — it has a different column model (numeric-id divisions, a detail
 * modal, blood bonuses, team avatars, wider pinned Widths).
 */

// Pinned-left columns: [Rank overall, Rank division, Team, count, Total].
// Same cumulative-sticky math both boards used; jeopardy uses different widths.
export const AD_LIKE_WIDTHS = [44, 44, 150, 56, 64]
export const adLikeLefts = AD_LIKE_WIDTHS.reduce(
  (acc, cur) => {
    acc.push(acc[acc.length - 1] + cur)
    return acc
  },
  [0]
)

export const ITEM_COUNT_PER_PAGE = 30

/** Compact point format: integers for large values, one decimal for small. */
export const fmtPts = (n: number) => (Math.abs(n) >= 100 ? Math.round(n).toString() : n.toFixed(1))

/** Per-service/hill status dot color, matching the challenge-panel palette. */
export const statusColor = (s?: string | null) => {
  switch (s) {
    case 'Ok':
      return 'teal'
    case 'Mumble':
      return 'yellow'
    case 'Offline':
      return 'red'
    default:
      return 'gray' // InternalError / never-checked
  }
}

/**
 * Subtle cell-background tint keyed to a service/hill check status — the same
 * hue as {@link statusColor} at low alpha, so a row reads as "this service is
 * Ok / broken" at a glance without drowning the colored mono numbers on top.
 */
export const statusBg = (status: string | null | undefined, theme: MantineTheme, dark: boolean): string =>
  alpha(theme.colors[statusColor(status)][dark ? 6 : 5], dark ? 0.22 : 0.16)

/** Row outline + wash applied to the "find my team" target for 2.5s. */
export const adLikeRowHighlight = (highlighted: boolean, theme: MantineTheme): CSSProperties | undefined =>
  highlighted
    ? {
        outline: `2px solid ${theme.colors[theme.primaryColor][4]}`,
        outlineOffset: -2,
        background: alpha(theme.colors[theme.primaryColor][4], 0.12),
        transition: 'background .3s ease, outline .3s ease',
      }
    : undefined

interface AdLikeRow {
  teamName?: string | null
  division?: string | null
}

/**
 * Owns the filter / pagination / division / highlight state both boards share:
 * keyword (debounced 400ms) + division filter, page reset on filter change,
 * row-window slicing, and the "find my team" jump-and-flash handler. Generic
 * over the row type so each board keeps its concrete row fields.
 */
export const useAdLikeScoreboardState = <T extends AdLikeRow>(rows: T[] | undefined, myTeamName: string | null) => {
  const [activePage, setPage] = useState(1)
  const [divisionName, setDivisionName] = useState<string | null>(null)
  const [keyword, setKeyword] = useState('')
  const [delayed] = useDebouncedValue(keyword, 400)
  const debouncedKeyword = keyword ? delayed : ''
  const [highlightedTeam, setHighlightedTeam] = useState<string | null>(null)

  // Neither A&D nor KotH endpoints expose a divisions array (unlike jeopardy),
  // so derive the filter options from the rows themselves.
  const divisionOptions = useMemo(() => {
    if (!rows) return []
    const seen = new Set<string>()
    const out: { value: string; label: string }[] = []
    for (const row of rows) {
      if (row.division && !seen.has(row.division)) {
        seen.add(row.division)
        out.push({ value: row.division, label: row.division })
      }
    }
    return out
  }, [rows])

  const selectValue = divisionName ?? 'all'
  const hasDivisionFilter = divisionOptions.length > 0
  // When a keyword search is active the list is filtered by name (not by
  // division), so the per-page position is neither a division rank nor an
  // overall rank — fall back to showing the true overall rank instead.
  const allRank = divisionName === null || debouncedKeyword.trim().length > 0

  const filteredList = useMemo(() => {
    if (!rows) return []
    const kw = debouncedKeyword.trim().toLowerCase()
    let list = rows
    if (kw.length > 0) {
      list = list.filter((s) => s.teamName?.toLowerCase().includes(kw))
    } else if (divisionName !== null) {
      list = list.filter((s) => s.division === divisionName)
    }
    return list
  }, [rows, debouncedKeyword, divisionName])

  const base = (activePage - 1) * ITEM_COUNT_PER_PAGE
  const currentItems = filteredList.slice(base, base + ITEM_COUNT_PER_PAGE)

  const findMyTeam = () => {
    if (!myTeamName) return
    const idx = rows?.findIndex((it) => it.teamName === myTeamName) ?? -1
    if (idx < 0) return
    setKeyword('')
    setDivisionName(null)
    const page = Math.floor(idx / ITEM_COUNT_PER_PAGE) + 1
    setPage(page)
    setHighlightedTeam(myTeamName)
    requestAnimationFrame(() => {
      const el = document.querySelector(`[data-team-name="${CSS.escape(myTeamName)}"]`)
      if (el instanceof HTMLElement) {
        el.scrollIntoView({
          behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth',
          block: 'center',
        })
        el.tabIndex = -1
        el.focus({ preventScroll: true })
      }
    })
    setTimeout(() => setHighlightedTeam(null), 2500)
  }

  return {
    activePage,
    setPage,
    divisionName,
    setDivisionName: (value: string | null) => { setDivisionName(value); setPage(1) },
    keyword,
    setKeyword: (value: string) => { setKeyword(value); setPage(1) },
    highlightedTeam,
    divisionOptions,
    selectValue,
    hasDivisionFilter,
    allRank,
    filteredList,
    base,
    currentItems,
    findMyTeam,
  }
}

interface AdLikeToolbarProps {
  divisionOptions: { value: string; label: string }[]
  selectValue: string
  hasDivisionFilter: boolean
  onDivisionChange: (div: string | null) => void
  myTeamName: string | null
  onFindMyTeam: () => void
  keyword: string
  onKeywordChange: (kw: string) => void
  /** Current round (tick) number. */
  currentRound: number
  /** Unix milliseconds for the current tick deadline. */
  roundEndsAt?: number | string | null
  scoringPaused?: boolean
  scoringPausedAt?: number | null
  /** Tick length in seconds (for the countdown tooltip). */
  tickSeconds?: number
  /** Frozen view — show "frozen" instead of a live countdown. */
  frozen?: boolean
}

/**
 * Current round number + a live "next tick in M:SS" countdown to <c>endsAt</c>.
 * Shared by the A&D and KotH boards. Re-renders once a second while live.
 */
type TickIndicatorProps = Pick<
  AdLikeToolbarProps,
  'currentRound' | 'roundEndsAt' | 'scoringPaused' | 'scoringPausedAt' | 'tickSeconds' | 'frozen'
>

const TickIndicator: FC<TickIndicatorProps> = ({
  currentRound: round,
  roundEndsAt,
  scoringPaused = false,
  scoringPausedAt,
  tickSeconds,
  frozen,
}) => {
  const { t } = useTranslation()
  const { colorScheme } = useMantineColorScheme()
  const now = useServerNow()

  const remaining = adRoundSecondsRemaining(roundEndsAt, now.valueOf(), scoringPaused, scoringPausedAt)
  const mmss = remaining == null ? null : `${Math.floor(remaining / 60)}:${(remaining % 60).toString().padStart(2, '0')}`
  const roundLabel = t('game.content.scoreboard.ad.round_label', { round, defaultValue: 'Round {{round}}' })
  let status = ''
  if (scoringPaused) {
    const paused = t('game.content.ad.scoring_paused', 'Scoring paused')
    status = remaining ? `${paused} · ${mmss}` : paused
  } else if (remaining === 0) {
    status = t('game.arena.awaiting_round_update', 'Awaiting round update')
  }
  let accessibleStatus = roundLabel
  if (frozen) {
    accessibleStatus = t('game.content.scoreboard.ad.round_frozen_status', {
      defaultValue: 'Round {{round}}, scoreboard frozen',
      round,
    })
  } else if (status) {
    accessibleStatus = `${roundLabel}, ${status}`
  } else if (mmss) {
    accessibleStatus = t('game.content.scoreboard.ad.round_status', {
      defaultValue: 'Round {{round}}, next tick in {{time}}',
      round,
      time: mmss,
    })
  }

  return (
    <Stack gap={0} align="flex-end" role="timer" aria-label={accessibleStatus}>
      <Text size="xs" fw={600} className={classes.text}>
        {roundLabel}
      </Text>
      {frozen ? (
        <Text size="xs" c="dimmed">
          {t('game.content.scoreboard.ad.frozen_short', 'frozen')}
        </Text>
      ) : status ? (
        <Text size="xs" c="dimmed" ta="end">
          {status}
        </Text>
      ) : (
        remaining !== null && (
          <Tooltip
            withinPortal
            label={t('game.content.scoreboard.ad.next_tick_tip', {
              seconds: tickSeconds ?? 0,
              defaultValue: 'Time until the next tick — services are re-checked and flags rotate every {{seconds}}s.',
            })}
          >
            <Group gap={3} wrap="nowrap" style={{ cursor: 'default' }}>
              <Icon path={mdiClockOutline} size={0.55} />
              <Text
                size="xs"
                c={remaining <= 5 ? `orange.${colorScheme === 'dark' ? 4 : 9}` : 'dimmed'}
                className={misc.ffmono}
              >
                {t('game.content.scoreboard.ad.next_tick', { time: mmss, defaultValue: 'next tick {{time}}' })}
              </Text>
            </Group>
          </Tooltip>
        )
      )}
    </Stack>
  )
}

/** Division select + Find-My-Team button + round/tick countdown + search. */
export const AdLikeToolbar: FC<AdLikeToolbarProps> = ({
  divisionOptions,
  selectValue,
  hasDivisionFilter,
  onDivisionChange,
  myTeamName,
  onFindMyTeam,
  keyword,
  onKeywordChange,
  ...clock
}) => {
  const { t } = useTranslation()

  return (
    <Grid gap="xs" align="center">
      <Grid.Col span={{ base: 12, xs: 6, md: myTeamName ? 3 : 6 }}>
        <Select
          defaultValue="all"
          data={[{ value: 'all', label: t('game.label.score_table.all_teams', 'All teams') }, ...divisionOptions]}
          value={selectValue}
          readOnly={!hasDivisionFilter}
          onChange={(div) => onDivisionChange(!div || div === 'all' ? null : div)}
          leftSection={<Icon path={mdiAccountGroup} size={1} />}
          aria-label={t('game.content.scoreboard.ad.filter_division', 'Filter scoreboard by division')}
          styles={{ input: { minHeight: 44 } }}
        />
      </Grid.Col>
      {myTeamName && (
        <Grid.Col span={{ base: 12, xs: 6, md: 3 }}>
          <Button
            variant="default"
            h={44}
            leftSection={<Icon path={mdiCrosshairsGps} size={0.9} />}
            onClick={onFindMyTeam}
            fullWidth
          >
            {t('game.button.find_my_team', 'Find My Team')}
          </Button>
        </Grid.Col>
      )}
      <Grid.Col span={{ base: 12, xs: 6, md: 3 }}>
        <Group justify="flex-end" gap="xs" h="100%">
          <TickIndicator {...clock} />
        </Group>
      </Grid.Col>
      <Grid.Col span={{ base: 12, xs: 6, md: 3 }}>
        <SearchInput
          label={t('game.placeholder.search_team', 'Search Team')}
          value={keyword}
          onChange={(value) => onKeywordChange(value)}
          styles={{ input: { minHeight: 44 } }}
        />
      </Grid.Col>
    </Grid>
  )
}

/** Empty sticky placeholders for the pinned columns in the upper header tiers. */
export const AdLikeHiddenCols: FC = () => (
  <>
    {[...Array(5).keys()].map((i) => (
      <Table.Th
        key={`hidden-${i}`}
        className={classes.left}
        style={{
          left: adLikeLefts[i],
          width: AD_LIKE_WIDTHS[i],
          minWidth: AD_LIKE_WIDTHS[i],
          maxWidth: AD_LIKE_WIDTHS[i],
        }}
      >
        &nbsp;
      </Table.Th>
    ))}
  </>
)

interface AdLikeCategoryHeaderRowProps {
  groups: { category: string; items: unknown[] }[]
  /** Sub-columns each service or hill spans (currently 4 metrics). */
  subColsPerItem: number
}

/**
 * Tier-1 colored category band — one cell per category group spanning its
 * items' sub-columns — plus the leading pinned placeholders and the trailing
 * flexible spacer that soaks up surplus width at min-width:100%.
 */
export const AdLikeCategoryHeaderRow: FC<AdLikeCategoryHeaderRowProps> = ({ groups, subColsPerItem }) => {
  const theme = useMantineTheme()
  const { colorScheme } = useMantineColorScheme()
  const categoryLabelMap = useChallengeCategoryLabelMap()

  return (
    <Table.Tr className={misc.noBorder}>
      <AdLikeHiddenCols />
      {groups.map((grp) => {
        const cate = categoryLabelMap.get(grp.category as ChallengeCategory)
        return (
          <Table.Th
            key={grp.category}
            colSpan={grp.items.length * subColsPerItem}
            className={classes.groupStart}
            h="2.4rem"
            style={
              cate
                ? {
                    backgroundColor: alpha(
                      theme.colors[cate.color][colorScheme === 'dark' ? 8 : 6],
                      colorScheme === 'dark' ? 0.15 : 0.2
                    ),
                  }
                : undefined
            }
          >
            <Group gap={4} wrap="nowrap" justify="center" w="100%">
              {cate && (
                <Icon path={cate.icon} size={0.8} color={theme.colors[cate.color][colorScheme === 'dark' ? 8 : 6]} />
              )}
              <Text c={cate?.color} className={classes.text} ff="text" fz="xs">
                {grp.category}
              </Text>
            </Group>
          </Table.Th>
        )
      })}
      {/* Flexible spacer — soaks up surplus when forced to min-width:100% with
          few challenges; spans all three header rows. */}
      <Table.Th rowSpan={3} aria-hidden />
    </Table.Tr>
  )
}

interface AdLikePinnedHeaderCellsProps {
  /** 4th pinned label — engine-specific ("Captures" / "Ticks"). */
  countLabel: string
  /** 5th pinned label — engine-specific ("Total"). */
  totalLabel: string
}

/** Tier-3 pinned column labels: Rank / Division / Team / count / Total. */
export const AdLikePinnedHeaderCells: FC<AdLikePinnedHeaderCellsProps> = ({ countLabel, totalLabel }) => {
  const { t } = useTranslation()

  const labels = [
    t('game.label.score_table.rank_total', 'Rank'),
    t('game.label.score_table.rank_division', 'Division'),
    t('common.label.team', 'Team'),
    countLabel,
    totalLabel,
  ]

  return (
    <>
      {labels.map((header, idx) => (
        <Table.Th key={idx} className={cx(classes.left, classes.header)} style={{ left: adLikeLefts[idx] }}>
          {header}
        </Table.Th>
      ))}
    </>
  )
}

interface AdLikePinnedRowCellsProps {
  rank: number
  teamName?: string | null
  division?: string | null
  total: number
  allRank: boolean
  tableRank: number
  /** 4th pinned cell value — engine-specific (captures / ticks held). */
  countValue: ReactNode
  /** Optional explanation for how this engine derived its total. */
  totalTooltip?: ReactNode
  /** When set, the team avatar+name becomes a button that opens team detail. */
  onOpenDetail?: () => void
  /** No score or activity yet: show a dash instead of a shared tie rank. */
  unranked?: boolean
}

/** Pinned-left body cells: rank, division rank, team avatar+name, count, total. */
export const AdLikePinnedRowCells: FC<AdLikePinnedRowCellsProps> = ({
  rank,
  teamName,
  division,
  total,
  allRank,
  tableRank,
  countValue,
  totalTooltip,
  onOpenDetail,
  unranked,
}) => {
  const theme = useMantineTheme()
  const { t } = useTranslation()
  const unrankedMark = (
    <span title={t('game.label.score_table.unranked', 'No score yet')}>
      <span aria-hidden="true">—</span>
      <VisuallyHidden>{t('game.label.score_table.unranked', 'No score yet')}</VisuallyHidden>
    </span>
  )

  const teamContent = (
    <Group justify="left" gap={5} wrap="nowrap" maw={AD_LIKE_WIDTHS[2] - 10}>
      <Avatar
        imageProps={{ loading: 'lazy' }}
        alt=""
        aria-hidden="true"
        radius="xl"
        size={30}
        color={theme.primaryColor}
      >
        {teamName?.slice(0, 1) ?? 'T'}
      </Avatar>
      <Stack gap={0} h="2.5rem" justify="center" w={AD_LIKE_WIDTHS[2] - 45}>
        <ScrollingText size="sm" text={teamName || ''} />
        {!!division && (
          <Text size="xs" c="dimmed" ta="start" truncate className={classes.text}>
            {division}
          </Text>
        )}
      </Stack>
    </Group>
  )

  return (
    <>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: adLikeLefts[0] }}>
        {unranked ? unrankedMark : rank || '-'}
      </Table.Td>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: adLikeLefts[1] }}>
        {unranked ? unrankedMark : allRank ? rank : tableRank}
      </Table.Td>
      <Table.Td className={classes.left} style={{ left: adLikeLefts[2] }}>
        {onOpenDetail ? (
          <UnstyledButton
            onClick={onOpenDetail}
            title={t('game.label.score_table.open_team_detail', {
              defaultValue: 'Open details for {{team}}',
              team: teamName || '',
            })}
            className={classes.teamDetailButton}
          >
            {teamContent}
          </UnstyledButton>
        ) : (
          teamContent
        )}
      </Table.Td>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: adLikeLefts[3] }}>
        {countValue}
      </Table.Td>
      <Table.Td className={cx(classes.mono, classes.left)} style={{ left: adLikeLefts[4] }}>
        {totalTooltip ? (
          <Tooltip label={totalTooltip} multiline maw={360} withinPortal>
            <span>{total.toFixed(1)}</span>
          </Tooltip>
        ) : (
          total.toFixed(1)
        )}
      </Table.Td>
    </>
  )
}

// The check verdicts that carry a cell tint (gray "n/a"/never-checked is the
// no-color default, so it's left off the key).
const AD_LIKE_LEGEND_STATUSES = ['Ok', 'Mumble', 'Offline']

/**
 * Floating status-color key, pinned over the empty top-left header cells
 * (above the Rank/Team/…/Total labels) on the A&D and KotH boards. Explains
 * the per-cell {@link statusBg} tints.
 */
export const AdLikeStatusLegend: FC = () => {
  const theme = useMantineTheme()
  const { t } = useTranslation()

  // Single compact row so it fits inside the empty top-left header cells
  // without spilling down over the body rows.
  return (
    <Box className={classes.legend}>
      <Group gap="sm" wrap="nowrap">
        <Text size="xs" fw={600} c="dimmed">
          {t('game.content.scoreboard.ad.column.status', 'Status')}
        </Text>
        {AD_LIKE_LEGEND_STATUSES.map((st) => (
          <Group key={st} gap={4} wrap="nowrap">
            <Box w={9} h={9} style={{ backgroundColor: theme.colors[statusColor(st)][6], borderRadius: 2 }} />
            <Text size="xs" c="dimmed">
              {st}
            </Text>
          </Group>
        ))}
      </Group>
    </Box>
  )
}
