import {
  Badge,
  Button,
  Combobox,
  Group,
  Paper,
  ScrollArea,
  Table,
  Text,
  Title,
  Card,
  ThemeIcon,
  UnstyledButton,
  Center,
  Modal,
  Stack,
  Input,
  Menu,
  Select,
  Loader,
  Tabs,
  Tooltip,
  Progress,
  VisuallyHidden,
  useCombobox,
} from '@mantine/core'
import { useDisclosure, useReducedMotion } from '@mantine/hooks'
import { modals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import {
  mdiCheckCircle,
  mdiGhost,
  mdiIpNetwork,
  mdiArrowUp,
  mdiArrowDown,
  mdiUnfoldMoreHorizontal,
  mdiInformation,
  mdiMagnify,
  mdiShieldAlert,
  mdiChevronDown,
  mdiAccountGroup,
  mdiAlertCircle,
  mdiClockOutline,
  mdiDownload,
  mdiCubeOutline,
  mdiFingerprint,
  mdiSwapHorizontal,
  mdiRefresh,
  mdiLockAlert,
  mdiChevronRight,
  mdiClose,
  mdiFilterVariant,
  mdiFilterRemoveOutline,
  mdiFlagVariant,
  mdiShieldSearch,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import relativeTime from 'dayjs/plugin/relativeTime'
import * as React from 'react'
import { FC, useState, useMemo, useCallback, useRef, useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { LoadingState } from '@Components/ui/LoadingState'
import { Metric } from '@Components/ui/Metric'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { tableScrollProps } from '@Components/ui/TableViewport'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { evidenceContribution } from '@Utils/AntiCheat'
import { useLanguage } from '@Utils/I18n'
import { showErrorMsg, tryGetErrorMsg, useParticipationStatusMap } from '@Utils/Shared'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import { useUrlTab } from '@Hooks/useUrlTab'
import type {
  AbnormalSolveResult,
  CheatReport,
  CollusionCompareResult,
  SequenceSuspectDetail,
  SuspicionRecordResult,
  CollusionGroupResult,
  CollusionTeamInfo,
  IdentityOverlapResult,
  IpAnalysisResult,
} from '@Api'
import api, { ParticipationStatus } from '@Api'
import classes from './CheatInfo.module.css'
import { CopyEvidenceValue, ReadableDetails } from './EvidenceFields'
import { FusedEvidencePanel } from './FusedEvidencePanel'
import { SuspicionEvidenceReviewPanel } from './SuspicionEvidenceReview'
import {
  initialFilters,
  latestSignal,
  matchesTeamIdentity,
  reviewBands,
  reviewQueue,
  signalLabel,
  type IncidentTeam,
  type ReviewFilters,
} from './reviewQueue'

dayjs.extend(relativeTime)

interface CheatInfoProps {
  report: CheatReport | null
  mutate?: () => Promise<CheatReport | undefined>
  canManageParticipations?: boolean
  globalSearch: string
  setGlobalSearch: (value: string) => void
  filters: ReviewFilters
  setFilters: React.Dispatch<React.SetStateAction<ReviewFilters>>
  onShowIncidents: (team: IncidentTeam) => void
}

interface SortConfig<T> {
  key: keyof T | null
  direction: 'asc' | 'desc'
}

function sortData<T>(data: T[], { key, direction }: SortConfig<T>) {
  if (!key) return data

  return [...data].sort((a, b) => {
    const valueA = a[key]
    const valueB = b[key]

    if (valueA === valueB) return 0
    let compare: number
    if (valueA == null) compare = 1
    else if (valueB == null) compare = -1
    else if (typeof valueA === 'number' && typeof valueB === 'number') compare = valueA - valueB
    else compare = String(valueA).localeCompare(String(valueB))
    return direction === 'asc' ? compare : -compare
  })
}

// ... ThSort ...
interface ThSortProps {
  children: React.ReactNode
  reversed: boolean
  sorted: boolean
  onSort(): void
  w?: string | number
  miw?: string | number
}

function ThSort({ children, reversed, sorted, onSort, w, miw }: ThSortProps) {
  const IconPath = sorted ? (reversed ? mdiArrowDown : mdiArrowUp) : mdiUnfoldMoreHorizontal
  return (
    <Table.Th w={w} miw={miw ?? w} scope="col" aria-sort={sorted ? (reversed ? 'descending' : 'ascending') : 'none'}>
      <UnstyledButton onClick={onSort} className={classes.control}>
        <Group justify="space-between">
          <Text fw={700} size="sm">
            {children}
          </Text>
          <Center className={classes.icon}>
            <Icon path={IconPath} size={0.7} aria-hidden />
          </Center>
        </Group>
      </UnstyledButton>
    </Table.Th>
  )
}

const AccessibleTableCaption: FC<{ children: React.ReactNode }> = ({ children }) => (
  <Table.Caption>
    <VisuallyHidden>{children}</VisuallyHidden>
  </Table.Caption>
)

const AnalysisEmptyState: FC<{
  filtered: boolean
  description: string
  onClearFilters: () => void
}> = ({ filtered, description, onClearFilters }) => {
  const { t } = useTranslation()

  return (
    <Center className={classes.emptyState} py="xl" role="status" aria-live="polite">
      <Stack align="center" gap="xs">
        <ThemeIcon size={48} radius="xl" color="gray" variant="light">
          <Icon path={filtered ? mdiMagnify : mdiInformation} size={1.4} aria-hidden />
        </ThemeIcon>
        <Text fw={600} size="md">
          {filtered
            ? t('game.cheat_analysis.no_filter_matches', 'No results match these filters')
            : t('game.cheat_analysis.no_signals_snapshot', 'No signals in this report')}
        </Text>
        <Text size="sm" c="dimmed" ta="center">
          {filtered
            ? t('game.cheat_analysis.try_different_filters', 'Try a different search or clear the filters.')
            : description}
        </Text>
        {filtered && (
          <Button size="xs" variant="default" onClick={onClearFilters}>
            {t('game.cheat_analysis.clear_filters', 'Clear filters')}
          </Button>
        )}
      </Stack>
    </Center>
  )
}

// ── Risk band & evidence tier presentation ──────────────────────────────────
// The band — derived server-side from the highest evidence tier that fired — is
// the headline. Network/identity signals land in "context" (gray) and never
// push a team into a high band, no matter how many fire.
// One discrete risk ladder, reused everywhere: alert(red) → orange → yellow → gray.
// 'alert' is the theme's registered red scale (ThemeOverride.ts) — token-correct
// vs raw 'red', and visually reserved for data-driven danger only.
const BAND_META: Record<string, { label: string; color: string; desc: string }> = {
  evidenced: { label: 'Evidenced', color: 'alert', desc: 'Hard cross-team evidence (flag/session movement)' },
  investigate: { label: 'Investigate', color: 'orange', desc: 'Strong automation / scanner evidence' },
  watch: { label: 'Watch', color: 'yellow', desc: 'Low-confidence behavioral heuristics' },
  context: { label: 'Context', color: 'gray', desc: 'Network / identity correlation only — not suspicion' },
  clean: { label: 'No scored signals', color: 'gray', desc: 'No scored signals in this report snapshot' },
}
const bandMeta = (band?: string) => BAND_META[band ?? 'clean'] ?? BAND_META.clean

const TIER_META: Record<string, { label: string; color: string }> = {
  hard: { label: 'Hard', color: 'alert' },
  strong: { label: 'Strong', color: 'orange' },
  behavioral: { label: 'Behavioral', color: 'yellow' },
  context: { label: 'Context', color: 'gray' },
}
const tierMeta = (tier?: string) => TIER_META[tier ?? 'behavioral'] ?? TIER_META.behavioral

// A timestamp is "real" only if it parses AND isn't the 0001-01-01 / epoch default
// that some backend rows fall back to when a Time field is left unset — which
// dayjs().fromNow() would otherwise render as the absurd "2025 years ago". Route
// every relative/absolute time render through these guards.
const isRealTime = (t?: string | number | null): boolean => {
  if (t === null || t === undefined || t === '' || t === 0) return false
  const d = dayjs(t)
  return d.isValid() && d.year() > 2000
}
const fmtAbsTime = (t: string | number | null | undefined, locale?: string | null, fmt = 'YYYY-MM-DD HH:mm:ss') =>
  isRealTime(t)
    ? dayjs(t)
        .locale(locale || 'en')
        .format(fmt)
    : '—'

const IP_TYPE_META: Record<string, { label: string; color: string; icon: string }> = {
  SharedIP: { label: 'Shared IP', color: 'blue', icon: mdiIpNetwork },
  SharedFingerprint: { label: 'Shared Fingerprint', color: 'violet', icon: mdiFingerprint },
  FingerprintChurn: { label: 'FP Churn', color: 'yellow', icon: mdiRefresh },
  IpChurn: { label: 'IP Churn', color: 'yellow', icon: mdiRefresh },
  CrossTeamIP: { label: 'Cross-Team IP', color: 'blue', icon: mdiSwapHorizontal },
  TokenAbuse: { label: 'Token Abuse', color: 'alert', icon: mdiLockAlert },
}

interface FilterDef {
  field: string
  description: string
  color: string
  icon: string
  example: string
}
interface ParsedFilter {
  field: string
  value: string
}
interface ParsedQuery {
  freeText: string
  filters: ParsedFilter[]
}

function parseSearchQuery(q: string): ParsedQuery {
  const filters: ParsedFilter[] = []
  const regex = /@(\w+):"([^"]*)"|@(\w+):([^\s@]+)/g
  const freeText = q
    .replace(regex, (_m, f1, v1, f2, v2) => {
      filters.push({ field: (f1 ?? f2).toLowerCase(), value: (v1 ?? v2).toLowerCase().trim() })
      return ''
    })
    .replace(/\s+/g, ' ')
    .trim()
  return { freeText, filters }
}

const IP_FILTER_DEFS: FilterDef[] = [
  { field: 'type', description: 'Anomaly type', color: 'orange', icon: mdiShieldAlert, example: '"shared ip"' },
  { field: 'ip', description: 'IP address / hash', color: 'blue', icon: mdiIpNetwork, example: '::ffff' },
  { field: 'time', description: 'Date or relative time', color: 'violet', icon: mdiClockOutline, example: '2025' },
  {
    field: 'details',
    description: 'Any detail field text',
    color: 'gray',
    icon: mdiInformation,
    example: 'source teams',
  },
]

const SOLVE_FILTER_DEFS: FilterDef[] = [
  { field: 'type', description: 'Solve anomaly type', color: 'orange', icon: mdiGhost, example: 'hoarding' },
  { field: 'challenge', description: 'Challenge name', color: 'teal', icon: mdiCubeOutline, example: 'web1' },
  { field: 'details', description: 'Detail field text', color: 'gray', icon: mdiInformation, example: 'seconds' },
  { field: 'time', description: 'Solve date/time', color: 'violet', icon: mdiClockOutline, example: '2025-01' },
]

const COLLUSION_FILTER_DEFS: FilterDef[] = [
  { field: 'team', description: 'Team name', color: 'blue', icon: mdiAccountGroup, example: 'aaa' },
  {
    field: 'similarity',
    description: 'Min similarity % (e.g. >80)',
    color: 'alert',
    icon: mdiAlertCircle,
    example: '>80',
  },
  { field: 'details', description: 'Detail text', color: 'gray', icon: mdiInformation, example: 'ring' },
]

const GLOBAL_FILTER_DEFS: FilterDef[] = [
  { field: 'team', description: 'Team name (All tabs)', color: 'blue', icon: mdiAccountGroup, example: 'aaa' },
  { field: 'ip', description: 'IP address (IP)', color: 'blue', icon: mdiIpNetwork, example: '192.168' },
  {
    field: 'type',
    description: 'Signal type (teams, network, solves)',
    color: 'orange',
    icon: mdiShieldAlert,
    example: 'hoarding',
  },
  { field: 'challenge', description: 'Challenge name (Solves)', color: 'teal', icon: mdiCubeOutline, example: 'web1' },
  { field: 'band', description: 'Risk band (Suspicion)', color: 'alert', icon: mdiAlertCircle, example: 'evidenced' },
  { field: 'score', description: 'Min risk score (Suspicion)', color: 'orange', icon: mdiAlertCircle, example: '>80' },
  { field: 'status', description: 'Status (Suspicion)', color: 'green', icon: mdiCheckCircle, example: 'approved' },
  {
    field: 'similarity',
    description: 'Similarity % (Collusion)',
    color: 'alert',
    icon: mdiAlertCircle,
    example: '>80',
  },
  { field: 'time', description: 'Date or time (IP, Solves)', color: 'violet', icon: mdiClockOutline, example: '2025' },
  { field: 'details', description: 'Detail text (Various)', color: 'gray', icon: mdiInformation, example: 'ring' },
]

const SmartSearch: FC<{
  value: string
  onChange: (v: string) => void
  placeholder?: string
  filterDefs: FilterDef[]
  searchRef?: React.RefObject<HTMLInputElement | null>
}> = ({ value, onChange, placeholder, filterDefs, searchRef }) => {
  const { t } = useTranslation()
  const localRef = useRef<HTMLInputElement>(null)
  const inputRef = searchRef ?? localRef
  const id = React.useId()
  const [atQuery, setAtQuery] = useState('')
  const combobox = useCombobox({
    onDropdownClose: () => combobox.resetSelectedOption(),
  })

  const matchingDefs = useMemo(
    () => filterDefs.filter((f) => atQuery === '' || f.field.startsWith(atQuery.toLowerCase())),
    [filterDefs, atQuery]
  )

  const handleChange = (v: string) => {
    onChange(v)
    const cursor = inputRef.current?.selectionStart ?? v.length
    const atMatch = v.slice(0, cursor).match(/@(\w*)$/)
    if (atMatch) {
      setAtQuery(atMatch[1])
      combobox.openDropdown()
    } else {
      combobox.closeDropdown()
    }
  }

  const selectFilter = (field: string) => {
    const cursor = inputRef.current?.selectionStart ?? value.length
    const before = value.slice(0, cursor)
    const after = value.slice(cursor)
    const atIdx = before.match(/@\w*$/)?.index ?? cursor
    const prefix = before.slice(0, atIdx)
    const space = prefix && !/\s$/.test(prefix) ? ' ' : ''
    const newVal = prefix + space + `@${field}:""` + after
    onChange(newVal)
    combobox.closeDropdown()
    setTimeout(() => {
      if (inputRef.current) {
        const pos = atIdx + space.length + field.length + 3
        inputRef.current.focus()
        inputRef.current.setSelectionRange(pos, pos)
      }
    }, 0)
  }

  const removeFilter = (field: string, val: string) => {
    const normalizedField = field.toLowerCase()
    const normalizedValue = val.toLowerCase().trim()
    const withoutFilter = value.replace(
      /@(\w+):"([^"]*)"|@(\w+):([^\s@]+)/g,
      (match, quotedField, quotedValue, plainField, plainValue) => {
        const matchField = (quotedField ?? plainField).toLowerCase()
        const matchValue = (quotedValue ?? plainValue).toLowerCase().trim()
        return matchField === normalizedField && matchValue === normalizedValue ? '' : match
      }
    )
    onChange(withoutFilter.replace(/\s+/g, ' ').trim())
    inputRef.current?.focus()
  }

  const parsed = useMemo(() => parseSearchQuery(value), [value])

  return (
    <Stack gap={0} maw="100%" miw={0}>
      <Input.Label htmlFor={id}>
        {filterDefs === GLOBAL_FILTER_DEFS
          ? t('game.cheat_analysis.search_all', 'Search')
          : t('game.cheat_analysis.refine', 'Refine this list')}
      </Input.Label>
      <Combobox store={combobox} onOptionSubmit={selectFilter} position="bottom-start" shadow="md" withinPortal>
        <Combobox.Target withExpandedAttribute>
          <SearchInput
            id={id}
            inputRef={inputRef}
            value={value}
            onChange={handleChange}
            placeholder={placeholder}
            label={
              filterDefs === GLOBAL_FILTER_DEFS
                ? t('game.cheat_analysis.search_label', 'Search and filter analysis results')
                : t('game.cheat_analysis.refine', 'Refine this list')
            }
            onBlur={() => combobox.closeDropdown()}
          />
        </Combobox.Target>
        <Combobox.Dropdown
          mah="min(20rem, calc(100dvh - 10rem))"
          style={{ maxWidth: 'calc(100vw - 2rem)', overflowY: 'auto' }}
        >
          <Combobox.Options>
            {matchingDefs.length === 0 && (
              <Combobox.Empty>
                {t('game.cheat_analysis.no_filter_matches', 'No results match these filters')}
              </Combobox.Empty>
            )}
            <Text size="xs" c="dimmed" px={4} pb={4} mb={2} style={{ borderBottom: '1px solid var(--app-border)' }}>
              {t('game.cheat_analysis.filter_hint_before', 'Type')}{' '}
              <Text span ff="monospace" c="var(--app-accent-text)" fw={700}>
                @field:"value"
              </Text>{' '}
              {t('game.cheat_analysis.filter_hint_after', 'to filter')}
            </Text>
            {matchingDefs.map((f) => (
              <Combobox.Option key={f.field} value={f.field} className={classes.filterOption}>
                <Group gap={8} px={4} py={3}>
                  <Badge
                    size="xs"
                    color={f.color}
                    variant="light"
                    leftSection={<Icon path={f.icon} size={0.4} aria-hidden />}
                    style={{ minWidth: 90, textAlign: 'center' }}
                  >
                    @{f.field}
                  </Badge>
                  <Text size="xs" c="dimmed" style={{ flex: 1 }}>
                    {f.description}
                  </Text>
                  <Text size="xs" c="var(--app-text-muted)" ff="monospace" fs="italic">
                    {f.example}
                  </Text>
                </Group>
              </Combobox.Option>
            ))}
          </Combobox.Options>
        </Combobox.Dropdown>
      </Combobox>
      {parsed.filters.length > 0 && (
        <Group gap={4} wrap="wrap" mt={4}>
          {parsed.filters.map((f, i) => {
            const label = `@${f.field}:${f.value || '\u2026'}`
            return (
              <Button
                key={`${f.field}:${f.value}:${i}`}
                size="xs"
                maw="100%"
                variant="default"
                rightSection={<Icon path={mdiClose} size={0.65} aria-hidden />}
                onClick={() => removeFilter(f.field, f.value)}
                aria-label={t('game.cheat_analysis.remove_filter', 'Remove {{field}} filter', { field: label })}
              >
                <Text span inherit truncate>
                  {label}
                </Text>
              </Button>
            )
          })}
        </Group>
      )}
    </Stack>
  )
}

const SuspicionRow = React.memo<{
  item: SuspicionRecordResult
  signal: string | null
  statusMap: ReturnType<typeof useParticipationStatusMap>
  canManageParticipations: boolean
  isChanging: boolean
  onStatusChange: (participationId: number, status: ParticipationStatus, name: string) => void
  onView: (item: SuspicionRecordResult) => void
}>(({ item, signal, statusMap, canManageParticipations, isChanging, onStatusChange, onView }) => {
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const score = item.score ?? 0
  const currentStatus = item.status ?? ParticipationStatus.Pending
  const statusMeta = statusMap.get(currentStatus)
  const band = bandMeta(item.band)
  const latest = latestSignal(item, signal)
  const teamName = item.teamName || t('common.label.unknown', 'Unknown')
  const openDetails = () => onView(item)
  return (
    <Table.Tr className={classes.teamRow} onClick={openDetails}>
      <Table.Td className={classes.teamName}>
        <Text size="sm" fw={700} className={classes.truncate} title={teamName}>
          {teamName}
        </Text>
        {item.teamId != null && (
          <Text size="xs" c="dimmed" ff="monospace">
            #{item.teamId}
          </Text>
        )}
      </Table.Td>
      <Table.Td className={classes.teamBand}>
        <Tooltip
          label={t(`game.cheat_analysis.band_desc.${item.band ?? 'clean'}`, band.desc)}
          withArrow
          multiline
          maw={280}
        >
          <Badge color={band.color} variant="light" className={classes.bandBadge}>
            {t(`game.cheat_analysis.band.${item.band ?? 'clean'}`, band.label)}
          </Badge>
        </Tooltip>
      </Table.Td>
      <Table.Td className={classes.teamScore}>
        <Text size="sm" fw={700} ff="monospace">
          <span className={classes.compactLabel}>{t('game.cheat_analysis.score', 'Score')} </span>
          {score.toLocaleString()}
        </Text>
      </Table.Td>
      <Table.Td className={classes.teamSignal}>
        <Text size="sm" fw={500}>
          {latest?.type ? signalLabel(latest.type) : '—'}
        </Text>
        {latest && (
          <Text size="xs" c="dimmed" ff="monospace">
            {fmtAbsTime(latest.time, locale, 'MMM D · HH:mm:ss')}
          </Text>
        )}
      </Table.Td>
      <Table.Td className={classes.teamStatus} onClick={(e) => e.stopPropagation()}>
        {canManageParticipations && item.participationId !== undefined ? (
          <Menu shadow="md" width={200}>
            <Menu.Target>
              <UnstyledButton
                className={classes.statusTrigger}
                aria-label={t('game.cheat_analysis.change_team_status', 'Change status for {{team}}', {
                  team: teamName,
                })}
                disabled={isChanging}
              >
                <Badge
                  size="sm"
                  color={statusMeta?.color || 'gray'}
                  variant="light"
                  rightSection={
                    isChanging ? <Loader size={10} /> : <Icon path={mdiChevronDown} size={0.55} aria-hidden />
                  }
                >
                  {statusMeta?.title || t('common.label.unknown', 'Unknown')}
                </Badge>
              </UnstyledButton>
            </Menu.Target>
            <Menu.Dropdown>
              <Menu.Label>{t('admin.label.participation_status', 'Status')}</Menu.Label>
              {Array.from(statusMap.entries())
                .filter(
                  ([status]) => status === ParticipationStatus.Accepted || status === ParticipationStatus.Suspended
                )
                .map(([status, meta]) => (
                  <Menu.Item
                    key={status}
                    leftSection={
                      <Icon
                        path={meta.iconPath}
                        size={0.8}
                        color={
                          status === ParticipationStatus.Suspended ? 'var(--app-danger-text)' : 'var(--app-positive-text)'
                        }
                        aria-hidden
                      />
                    }
                    onClick={() => onStatusChange(item.participationId!, status, teamName)}
                    disabled={currentStatus === status || isChanging}
                  >
                    {meta.actionLabel}
                  </Menu.Item>
                ))}
            </Menu.Dropdown>
          </Menu>
        ) : (
          <Badge size="sm" color={statusMeta?.color || 'gray'} variant="light">
            {statusMeta?.title || t('common.label.unknown', 'Unknown')}
          </Badge>
        )}
      </Table.Td>
      <Table.Td className={classes.teamReview}>
        <Button
          size="xs"
          variant="subtle"
          rightSection={<Icon path={mdiChevronRight} size={0.75} aria-hidden />}
          onClick={(event) => {
            event.stopPropagation()
            openDetails()
          }}
          aria-label={t('game.cheat_analysis.open_team_suspicion', 'Review evidence for {{team}}', {
            team: teamName,
          })}
        >
          {t('game.cheat_analysis.review', 'Review')}
        </Button>
      </Table.Td>
    </Table.Tr>
  )
})

function AnalysisHeading({ title, shown, total }: { title: string; shown: number; total: number }) {
  const { t } = useTranslation()
  return (
    <Group justify="space-between" mb="xs" gap="xs" className={classes.analysisHeading}>
      <Title order={3} size="h4">
        {title}
      </Title>
      <Text size="sm" c="dimmed" role="status" aria-atomic="true">
        {t('game.cheat_analysis.result_count', '{{shown}} of {{total}} records', { shown, total })}
      </Text>
    </Group>
  )
}

interface TeamReviewLink {
  team?: SuspicionRecordResult
  onView: (team: SuspicionRecordResult) => void
}

function SignalTeam({ name, team, onView }: TeamReviewLink & { name?: string }) {
  const { t } = useTranslation()
  const label = name || t('common.label.unknown', 'Unknown')
  return (
    <Stack gap={0} align="flex-start">
      <Text size="sm" fw={700}>
        {label}
      </Text>
      {team && (
        <Button
          size="xs"
          variant="subtle"
          className={classes.quickReview}
          aria-label={t('game.cheat_analysis.open_team_suspicion', 'Review evidence for {{team}}', { team: label })}
          rightSection={<Icon path={mdiChevronRight} size={0.7} aria-hidden />}
          onClick={() => onView(team)}
        >
          {t('game.cheat_analysis.review', 'Review')}
        </Button>
      )}
    </Stack>
  )
}

function SignalTime({ time, locale }: { time?: number; locale: string | null }) {
  return (
    <Text size="xs" ff="monospace" c="dimmed">
      {fmtAbsTime(time, locale, 'MMM D, YYYY')}
      {isRealTime(time) && (
        <>
          <br />
          {fmtAbsTime(time, locale, 'HH:mm:ss')}
        </>
      )}
    </Text>
  )
}

const IpAnalysisRow = React.memo<
  TeamReviewLink & {
    item: IpAnalysisResult
    locale: string | null
  }
>(({ item, locale, team, onView }) => {
  const { t } = useTranslation()
  const meta = (item.type ? IP_TYPE_META[item.type] : undefined) ?? {
    label: item.type ? signalLabel(item.type) : t('common.label.unknown', 'Unknown'),
    color: 'gray',
    icon: mdiInformation,
  }
  return (
    <Table.Tr>
      <Table.Td>
        <SignalTeam name={item.teamName} team={team} onView={onView} />
      </Table.Td>
      <Table.Td>
        <Badge
          color={meta.color}
          variant="light"
          className={classes.bandBadge}
          leftSection={<Icon path={meta.icon} size={0.65} aria-hidden />}
        >
          {t(`game.cheat_analysis.ip_type.${item.type}`, meta.label)}
        </Badge>
      </Table.Td>
      <Table.Td>
        <Group gap={4} wrap="nowrap">
          <Text ff="monospace" fz="xs" miw={0}>
            {item.ip || '—'}
          </Text>
          {item.ip && <CopyEvidenceValue value={item.ip} />}
        </Group>
      </Table.Td>
      <Table.Td>
        <SignalTime time={item.time} locale={locale} />
      </Table.Td>
      <Table.Td>
        <ReadableDetails details={item.details} />
      </Table.Td>
    </Table.Tr>
  )
})

const AbnormalSolveRow = React.memo<
  TeamReviewLink & {
    item: AbnormalSolveResult
    locale: string | null
  }
>(({ item, locale, team, onView }) => {
  const { t } = useTranslation()
  const typeIcon = item.type === 'NoDownload' ? mdiDownload : item.type === 'NoContainer' ? mdiCubeOutline : mdiGhost
  return (
    <Table.Tr>
      <Table.Td>
        <SignalTeam name={item.teamName} team={team} onView={onView} />
      </Table.Td>
      <Table.Td>
        <Text size="sm">{item.challengeName || t('common.label.unknown', 'Unknown')}</Text>
      </Table.Td>
      <Table.Td>
        <Badge
          variant="light"
          className={classes.bandBadge}
          color="orange"
          leftSection={<Icon path={typeIcon} size={0.65} aria-hidden />}
        >
          {item.type
            ? t(`game.cheat_analysis.solve_type.${item.type}`, signalLabel(item.type))
            : t('common.label.unknown', 'Unknown')}
        </Badge>
      </Table.Td>
      <Table.Td>
        <ReadableDetails details={item.details} />
      </Table.Td>
      <Table.Td>
        <SignalTime time={item.solveTime} locale={locale} />
      </Table.Td>
    </Table.Tr>
  )
})

const CollusionGroupRow = React.memo<{
  item: CollusionGroupResult
  onView: (item: CollusionGroupResult) => void
}>(({ item, onView }) => {
  const { t } = useTranslation()
  const rsi = item.averageRsi ?? 0
  const rsiPct = +(rsi * 100).toFixed(1)
  const rsiColor = rsi > 0.9 ? 'alert' : rsi > 0.8 ? 'orange' : 'yellow'
  const commonCount = item.commonSolves?.length ?? 0

  return (
    <Table.Tr>
      <Table.Td>
        <Stack gap={4}>
          {item.teams?.map((team) => (
            <Text key={team.participationId ?? team.id} size="sm" fw={600}>
              {team.name}
            </Text>
          ))}
        </Stack>
      </Table.Td>
      <Table.Td>
        <Stack gap={3}>
          <Group gap={6} justify="space-between">
            <Text fz="xs" fw={700} c={rsiColor}>
              {rsiPct}%
            </Text>
            <Badge size="xs" color={rsiColor} variant="light">
              {rsi > 0.9
                ? t('game.cheat_analysis.overlap.very_high', 'Very high overlap')
                : rsi > 0.8
                  ? t('game.cheat_analysis.overlap.high', 'High overlap')
                  : t('game.cheat_analysis.overlap.moderate', 'Moderate overlap')}
            </Badge>
          </Group>
          <Progress
            value={rsiPct}
            color={rsiColor}
            size="xs"
            radius="xs"
            aria-label={t('game.cheat_analysis.similarity_value', 'Similarity: {{value}}%', { value: rsiPct })}
          />
        </Stack>
      </Table.Td>
      <Table.Td>
        <Text size="sm">{item.commonSolves?.slice(0, 3).join(', ') || '—'}</Text>
        {commonCount > 3 && (
          <details className={classes.moreSolves}>
            <summary>{t('game.cheat_analysis.more', '+{{count}} more', { count: commonCount - 3 })}</summary>
            {item.commonSolves?.slice(3).join(', ')}
          </details>
        )}
      </Table.Td>
      <Table.Td>
        <ReadableDetails details={item.details} />
      </Table.Td>
      <Table.Td>
        <Button
          variant="default"
          size="xs"
          onClick={() => onView(item)}
          aria-label={[
            t('game.cheat_analysis.compare', 'Compare'),
            ...(item.teams ?? []).map((team) => team.name),
          ].join(' · ')}
        >
          {t('game.cheat_analysis.compare', 'Compare')}
        </Button>
      </Table.Td>
    </Table.Tr>
  )
})

export const CheatInfo: FC<CheatInfoProps> = ({
  report,
  mutate,
  canManageParticipations = false,
  globalSearch,
  setGlobalSearch,
  filters,
  setFilters,
  onShowIncidents,
}) => {
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const statusMap = useParticipationStatusMap()
  const params = useParams()
  const gameId = parseInt(params.id || '0')

  // 1. IP Analysis Sort State
  const [ipSort, setIpSort] = useState<SortConfig<IpAnalysisResult>>({ key: null, direction: 'asc' })

  // 2. Abnormal Solves Sort State
  const [solveSort, setSolveSort] = useState<SortConfig<AbnormalSolveResult>>({ key: null, direction: 'asc' })

  // 3. Suspicion Sort State
  // Default to the server's band-first order (hard evidence on top); clicking the
  // Score header switches to an explicit raw-total sort.
  const [suspSort, setSuspSort] = useState<SortConfig<SuspicionRecordResult>>({ key: 'band', direction: 'desc' })

  const [opened, { open, close }] = useDisclosure(false)
  const [selectedGroup, setSelectedGroup] = useState<CollusionGroupResult | null>(null)

  // Suspicion Modal
  const [susOpened, { open: openSus, close: closeSus }] = useDisclosure(false)
  const [selectedSuspicion, setSelectedSuspicion] = useState<SuspicionRecordResult | null>(null)
  const [reviewEventId, setReviewEventId] = useState<number | null>(null)
  const [changingParticipationId, setChangingParticipationId] = useState<number | null>(null)

  const closeSuspicionDetails = useCallback(() => {
    setReviewEventId(null)
    closeSus()
  }, [closeSus])

  // Search states
  const [ipSearch, setIpSearch] = useState('')
  const [solveSearch, setSolveSearch] = useState('')
  const [collusionSearch, setCollusionSearch] = useState('')
  const [refineTab, setRefineTab] = useState<string | null>(null)
  const [showFilters, setShowFilters] = useState(false)
  const [eventScope, setEventScope] = useState<'all' | 'scored' | 'unscored'>('all')
  const [eventType, setEventType] = useState<string | null>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const filtersId = React.useId()
  const globalParsed = useMemo(() => parseSearchQuery(globalSearch), [globalSearch])

  // Pagination states
  const [ipPage, setIpPage] = useState(1)
  const [solvePage, setSolvePage] = useState(1)
  const [collusionPage, setCollusionPage] = useState(1)
  const [identityPage, setIdentityPage] = useState(1)
  const [suspPage, setSuspPage] = useState(1)
  const ITEMS_PER_PAGE = 50

  // Pair selection for drill-down
  const [teamAId, setTeamAId] = useState<number | null>(null)
  const [teamBId, setTeamBId] = useState<number | null>(null)
  const [activeTab, setActiveTab] = useUrlTab(
    'section',
    ['suspicion', 'network-device', 'abnormal-solves', 'collusion', 'identity'],
    'suspicion'
  )
  const evidenceTabsRef = useRef<HTMLDivElement>(null)
  const reducedMotion = useReducedMotion()

  useEffect(() => {
    const scroller = evidenceTabsRef.current
    const activeItem = scroller?.querySelector<HTMLElement>('[role="tab"][data-active]')
    if (!scroller || !activeItem) return

    const left = activeItem.getBoundingClientRect().left - scroller.getBoundingClientRect().left
    if (left >= 0 && left + activeItem.offsetWidth <= scroller.clientWidth) return
    const target = scroller.scrollLeft + left - (scroller.clientWidth - activeItem.offsetWidth) / 2
    scroller.scrollTo({ left: Math.max(0, target), behavior: reducedMotion ? 'auto' : 'smooth' })
  }, [activeTab, reducedMotion])

  // Detail lists carry a team ID, but no participation ID. A shortcut is
  // safe only when that team maps to a single row in this event report.
  const teamsById = useMemo(() => {
    const teams = new Map<number, SuspicionRecordResult | undefined>()
    for (const row of report?.suspicionList ?? []) {
      if (row.teamId != null) teams.set(row.teamId, teams.has(row.teamId) ? undefined : row)
    }
    return teams
  }, [report?.suspicionList])

  useEffect(() => {
    if (!susOpened || !selectedSuspicion) return
    const refreshed =
      selectedSuspicion.participationId != null
        ? report?.suspicionList?.find((item) => item.participationId === selectedSuspicion.participationId)
        : selectedSuspicion.teamId != null
          ? teamsById.get(selectedSuspicion.teamId)
          : undefined
    if (refreshed) {
      setSelectedSuspicion(refreshed)
    } else {
      setSelectedSuspicion(null)
      closeSuspicionDetails()
    }
  }, [closeSuspicionDetails, report?.suspicionList, selectedSuspicion, susOpened, teamsById])

  // 5. Collusion Group Sort State
  const [collusionSort, setCollusionSort] = useState<SortConfig<CollusionGroupResult>>({
    key: 'averageRsi',
    direction: 'desc',
  })

  // Reset pagination on search or sort change
  useEffect(() => {
    setIpPage(1)
    setSolvePage(1)
    setCollusionPage(1)
    setSuspPage(1)
    setIdentityPage(1)
  }, [globalSearch])

  useEffect(() => {
    setIpPage(1)
  }, [ipSearch, ipSort])
  useEffect(() => {
    setSolvePage(1)
  }, [solveSearch, solveSort])
  useEffect(() => {
    setCollusionPage(1)
  }, [collusionSearch, collusionSort])
  useEffect(() => {
    setSuspPage(1)
  }, [filters, suspSort])

  const compareRequest = useCallback(
    async (signal: AbortSignal) => {
      if (teamAId === null || teamBId === null) throw new Error('Select two teams before comparing evidence')
      return (await api.cheatReport.cheatReportCompare(gameId, teamAId, teamBId, { signal })).data
    },
    [gameId, teamAId, teamBId]
  )
  const {
    data: drilledSolves,
    error: drillError,
    isLoading: isDrilling,
    isValidating: isDrillRefreshing,
    mutate: retryDrill,
  } = useChallengePolling<CollusionCompareResult>({
    key:
      opened && teamAId !== null && teamBId !== null
        ? `/api/game/${gameId}/cheatreport/compare?participationA=${teamAId}&participationB=${teamBId}#one-shot`
        : null,
    active: opened && teamAId !== null && teamBId !== null,
    refreshInterval: 0,
    revalidateOnFocus: false,
    revalidateOnReconnect: false,
    request: compareRequest,
  })

  const defaultTeamAId = selectedGroup?.teams?.[0]?.participationId
  const defaultTeamBId = selectedGroup?.teams?.[1]?.participationId
  const embeddedComparison = useMemo<CollusionCompareResult | undefined>(() => {
    if (
      !selectedGroup?.detailedSolves ||
      teamAId === null ||
      teamBId === null ||
      teamAId !== defaultTeamAId ||
      teamBId !== defaultTeamBId
    ) {
      return undefined
    }

    return {
      rsi: selectedGroup.averageRsi ?? 0,
      details: selectedGroup.detailedSolves,
    }
  }, [defaultTeamAId, defaultTeamBId, selectedGroup, teamAId, teamBId])
  const activeComparison = drilledSolves ?? embeddedComparison

  const handleViewDetails = (item: CollusionGroupResult) => {
    setSelectedGroup(item)
    if (item.teams && item.teams.length >= 2) {
      setTeamAId(item.teams[0].participationId ?? null)
      setTeamBId(item.teams[1].participationId ?? null)
    } else {
      setTeamAId(null)
      setTeamBId(null)
    }
    open()
  }

  const closeCollusionDetails = () => {
    close()
    setSelectedGroup(null)
    setTeamAId(null)
    setTeamBId(null)
  }

  const handleViewSuspicion = useCallback(
    (item: SuspicionRecordResult) => {
      setReviewEventId(null)
      setEventScope('all')
      setEventType(activeTab === 'suspicion' ? filters.signal : null)
      setSelectedSuspicion(item)
      openSus()
    },
    [activeTab, filters.signal, openSus]
  )

  const updateParticipationStatus = useCallback(
    async (participationId: number, status: ParticipationStatus) => {
      setChangingParticipationId(participationId)
      try {
        await api.admin.adminParticipation(participationId, { status })
        await mutate?.()
        showNotification({ title: t('common.notify.success'), message: t('common.notify.updated'), color: 'green' })
      } catch (e) {
        showErrorMsg(e, t)
      } finally {
        setChangingParticipationId(null)
      }
    },
    [t, mutate]
  )

  const handleStatusChange = useCallback(
    (participationId: number, status: ParticipationStatus, name: string) => {
      if (!canManageParticipations) return
      const action = statusMap.get(status)
      if (!action) return
      const suspending = status === ParticipationStatus.Suspended
      modals.openConfirmModal({
        ...confirmationProps(t, action.actionLabel),
        title: suspending
          ? t('game.cheat_analysis.confirm_suspend_title', 'Suspend this participation?')
          : t('game.cheat_analysis.confirm_accept_title', 'Accept this participation?'),
        children: (
          <Text size="sm">
            <Text span fw={700} style={{ overflowWrap: 'anywhere' }}>
              {name}
            </Text>
            <br />
            {suspending
              ? t(
                  'game.cheat_analysis.confirm_suspend_body',
                  'This affects the team’s ability to participate. Review the evidence before continuing.'
                )
              : t(
                  'game.cheat_analysis.confirm_accept_body',
                  'This restores the participation status. Existing evidence remains available for audit.'
                )}
          </Text>
        ),
        confirmProps: { color: action.actionColor },
        onConfirm: () => void updateParticipationStatus(participationId, status),
      })
    },
    [canManageParticipations, statusMap, t, updateParticipationStatus]
  )

  const sortedIpAnalysis = useMemo(() => {
    if (!report?.ipAnalysis) return []
    let data = report.ipAnalysis

    const localParsed = ipSearch ? parseSearchQuery(ipSearch) : { freeText: '', filters: [] }
    const combinedFilters = [...globalParsed.filters, ...localParsed.filters]

    if (globalParsed.freeText || localParsed.freeText || combinedFilters.length > 0) {
      data = data.filter((item) => {
        for (const f of combinedFilters) {
          switch (f.field) {
            case 'team':
              if (!matchesTeamIdentity(item, f.value)) return false
              break
            case 'type': {
              const label = ((item.type ? IP_TYPE_META[item.type]?.label : '') ?? '').toLowerCase()
              if (!item.type?.toLowerCase().includes(f.value) && !label.includes(f.value)) return false
              break
            }
            case 'ip':
              if (!item.ip?.toLowerCase().includes(f.value)) return false
              break
            case 'details':
              if (!item.details?.toLowerCase().includes(f.value)) return false
              break
            case 'time':
              const abs = item.time ? dayjs(item.time).format('YYYY-MM-DD HH:mm:ss') : ''
              const rel = item.time ? dayjs(item.time).fromNow() : ''
              if (!abs.includes(f.value) && !rel.toLowerCase().includes(f.value)) return false
              break
            default:
              return false // Hide row if filter field is unsupported
          }
        }

        const checkFreeText = (q: string) =>
          matchesTeamIdentity(item, q) ||
          item.type?.toLowerCase().includes(q) ||
          item.ip?.toLowerCase().includes(q) ||
          item.details?.toLowerCase().includes(q)
        if (globalParsed.freeText && !checkFreeText(globalParsed.freeText.toLowerCase())) return false
        if (localParsed.freeText && !checkFreeText(localParsed.freeText.toLowerCase())) return false

        return true
      })
    }
    return sortData(data, ipSort)
  }, [report?.ipAnalysis, ipSearch, globalParsed, ipSort])

  const paginatedIpAnalysis = useMemo(() => {
    const start = (ipPage - 1) * ITEMS_PER_PAGE
    return sortedIpAnalysis.slice(start, start + ITEMS_PER_PAGE)
  }, [sortedIpAnalysis, ipPage])

  const sortedAbnormalSolves = useMemo(() => {
    if (!report?.abnormalSolves) return []
    let data = report.abnormalSolves

    const localParsed = solveSearch ? parseSearchQuery(solveSearch) : { freeText: '', filters: [] }
    const combinedFilters = [...globalParsed.filters, ...localParsed.filters]

    if (globalParsed.freeText || localParsed.freeText || combinedFilters.length > 0) {
      data = data.filter((item) => {
        for (const f of combinedFilters) {
          switch (f.field) {
            case 'team':
              if (!matchesTeamIdentity(item, f.value)) return false
              break
            case 'type':
              if (!item.type?.toLowerCase().includes(f.value)) return false
              break
            case 'challenge':
              if (!item.challengeName?.toLowerCase().includes(f.value)) return false
              break
            case 'details':
              if (!item.details?.toLowerCase().includes(f.value)) return false
              break
            case 'time':
              const abs = dayjs(item.solveTime).format('YYYY-MM-DD HH:mm:ss')
              const rel = dayjs(item.solveTime).fromNow()
              if (!abs.includes(f.value) && !rel.toLowerCase().includes(f.value)) return false
              break
            default:
              return false
          }
        }

        const checkFreeText = (q: string) =>
          matchesTeamIdentity(item, q) ||
          item.challengeName?.toLowerCase().includes(q) ||
          item.type?.toLowerCase().includes(q) ||
          item.details?.toLowerCase().includes(q)
        if (globalParsed.freeText && !checkFreeText(globalParsed.freeText.toLowerCase())) return false
        if (localParsed.freeText && !checkFreeText(localParsed.freeText.toLowerCase())) return false

        return true
      })
    }
    return sortData(data, solveSort)
  }, [report?.abnormalSolves, solveSearch, globalParsed, solveSort])

  const paginatedAbnormalSolves = useMemo(() => {
    const start = (solvePage - 1) * ITEMS_PER_PAGE
    return sortedAbnormalSolves.slice(start, start + ITEMS_PER_PAGE)
  }, [sortedAbnormalSolves, solvePage])

  const sortedCollusionGroups = useMemo(() => {
    if (!report?.collusionGroups) return []
    let data = report.collusionGroups

    const localParsed = collusionSearch ? parseSearchQuery(collusionSearch) : { freeText: '', filters: [] }
    const combinedFilters = [...globalParsed.filters, ...localParsed.filters]

    if (globalParsed.freeText || localParsed.freeText || combinedFilters.length > 0) {
      data = data.filter((item) => {
        for (const f of combinedFilters) {
          switch (f.field) {
            case 'team':
              if (!item.teams?.some((t: CollusionTeamInfo) => t.name?.toLowerCase().includes(f.value))) return false
              break
            case 'similarity':
              const m = f.value.match(/^>?(\d+)$/)
              if (m && (item.averageRsi ?? 0) * 100 < parseInt(m[1])) return false
              break
            case 'details':
              if (!item.details?.toLowerCase().includes(f.value)) return false
              break
            default:
              return false
          }
        }

        const checkFreeText = (q: string) =>
          item.teams?.some((t: CollusionTeamInfo) => t.name?.toLowerCase().includes(q)) ||
          item.details?.toLowerCase().includes(q) ||
          item.commonSolves?.some((c: string) => c.toLowerCase().includes(q))
        if (globalParsed.freeText && !checkFreeText(globalParsed.freeText.toLowerCase())) return false
        if (localParsed.freeText && !checkFreeText(localParsed.freeText.toLowerCase())) return false

        return true
      })
    }
    return sortData(data, collusionSort)
  }, [report?.collusionGroups, collusionSearch, globalParsed, collusionSort])

  const paginatedCollusionGroups = useMemo(() => {
    const start = (collusionPage - 1) * ITEMS_PER_PAGE
    return sortedCollusionGroups.slice(start, start + ITEMS_PER_PAGE)
  }, [sortedCollusionGroups, collusionPage])

  const queue = useMemo(
    () => reviewQueue(report?.suspicionList ?? [], globalParsed, filters, statusMap),
    [report?.suspicionList, globalParsed, filters, statusMap]
  )
  const sortedSuspicionList = useMemo(() => {
    const data = queue.results
    const asc = suspSort.direction === 'asc'
    if (suspSort.key === 'teamName') {
      return [...data].sort((a, b) => {
        const cmp = (a.teamName || '').localeCompare(b.teamName || '')
        return asc ? cmp : -cmp
      })
    }
    if (suspSort.key === 'score') {
      // Explicit user intent: sort by RAW total across bands, so an admin can
      // pull a high-scoring automation (Investigate) case above a marginal
      // hard one if they choose. (The default keeps band-first ordering.)
      return [...data].sort((a, b) => (asc ? (a.score ?? 0) - (b.score ?? 0) : (b.score ?? 0) - (a.score ?? 0)))
    }
    // Default: trust the server's band-first, deterministically tie-broken order
    // (hard evidence always on top); reverse for ascending.
    return asc ? [...data].reverse() : data
  }, [queue.results, suspSort])

  const paginatedSuspicionList = useMemo(() => {
    const start = (suspPage - 1) * ITEMS_PER_PAGE
    return sortedSuspicionList.slice(start, start + ITEMS_PER_PAGE)
  }, [sortedSuspicionList, suspPage])

  useEffect(() => {
    setIpPage((page) => Math.min(page, Math.max(1, Math.ceil(sortedIpAnalysis.length / ITEMS_PER_PAGE))))
  }, [sortedIpAnalysis.length])
  useEffect(() => {
    setSolvePage((page) => Math.min(page, Math.max(1, Math.ceil(sortedAbnormalSolves.length / ITEMS_PER_PAGE))))
  }, [sortedAbnormalSolves.length])
  useEffect(() => {
    setCollusionPage((page) => Math.min(page, Math.max(1, Math.ceil(sortedCollusionGroups.length / ITEMS_PER_PAGE))))
  }, [sortedCollusionGroups.length])
  useEffect(() => {
    setSuspPage((page) => Math.min(page, Math.max(1, Math.ceil(sortedSuspicionList.length / ITEMS_PER_PAGE))))
  }, [sortedSuspicionList.length])

  const filteredIdentityOverlaps = useMemo(() => {
    const data = report?.identityOverlaps ?? []
    if (!globalParsed.freeText && globalParsed.filters.length === 0) return data

    return data.filter((item: IdentityOverlapResult) => {
      for (const filter of globalParsed.filters) {
        switch (filter.field) {
          case 'team':
            if (!item.teamNames?.some((name) => name.toLowerCase().includes(filter.value))) return false
            break
          case 'ip':
            if (item.kind !== 'ip' || !item.value?.toLowerCase().includes(filter.value)) return false
            break
          case 'type':
            if (!item.kind?.toLowerCase().includes(filter.value)) return false
            break
          default:
            return false
        }
      }

      if (!globalParsed.freeText) return true
      const query = globalParsed.freeText.toLowerCase()
      return Boolean(
        item.kind?.toLowerCase().includes(query) ||
        item.value?.toLowerCase().includes(query) ||
        item.teamNames?.some((name) => name.toLowerCase().includes(query))
      )
    })
  }, [globalParsed, report?.identityOverlaps])

  const paginatedIdentityOverlaps = filteredIdentityOverlaps.slice(
    (identityPage - 1) * ITEMS_PER_PAGE,
    identityPage * ITEMS_PER_PAGE
  )
  useEffect(() => {
    setIdentityPage((page) => Math.min(page, Math.max(1, Math.ceil(filteredIdentityOverlaps.length / ITEMS_PER_PAGE))))
  }, [filteredIdentityOverlaps.length])

  const handleSort = <T,>(
    setSort: React.Dispatch<React.SetStateAction<SortConfig<T>>>,
    currentSort: SortConfig<T>,
    key: keyof T
  ) => {
    const direction = currentSort.key === key && currentSort.direction === 'asc' ? 'desc' : 'asc'
    setSort({ key, direction })
  }

  const hasTeamFilters = Boolean(filters.band || filters.status || filters.signal)
  const refinement =
    activeTab === 'network-device'
      ? { value: ipSearch, onChange: setIpSearch, defs: IP_FILTER_DEFS }
      : activeTab === 'abnormal-solves'
        ? { value: solveSearch, onChange: setSolveSearch, defs: SOLVE_FILTER_DEFS }
        : activeTab === 'collusion'
          ? { value: collusionSearch, onChange: setCollusionSearch, defs: COLLUSION_FILTER_DEFS }
          : null
  const resetFilters = () => {
    setGlobalSearch('')
    refinement?.onChange('')
    setRefineTab(null)
    if (activeTab === 'suspicion') setFilters(initialFilters)
    searchRef.current?.focus()
  }
  const refining = refineTab === activeTab || Boolean(refinement?.value)
  const isFiltered = Boolean(
    globalSearch.trim() || refinement?.value.trim() || (activeTab === 'suspicion' && hasTeamFilters)
  )
  const eventTypes = useMemo(() => {
    const types = new Set<string>()
    for (const event of selectedSuspicion?.events ?? []) if (event.type) types.add(event.type)
    if (eventType) types.add(eventType)
    return [...types].sort().map((value) => ({ value, label: signalLabel(value) }))
  }, [selectedSuspicion, eventType])
  const matchingEvents = selectedSuspicion?.events?.filter((event) => !eventType || event.type === eventType) ?? []
  const countedEvents = matchingEvents.filter((event) => event.counted ?? evidenceContribution(event) !== 0)
  const visibleEvents =
    eventScope === 'all'
      ? matchingEvents
      : eventScope === 'scored'
        ? countedEvents
        : matchingEvents.filter((event) => !(event.counted ?? evidenceContribution(event) !== 0))
  const scopes = [
    { value: 'all', label: t('game.cheat_analysis.all_events', 'All events'), count: matchingEvents.length },
    { value: 'scored', label: t('game.cheat_analysis.scored', 'Scored'), count: countedEvents.length },
    {
      value: 'unscored',
      label: t('game.cheat_analysis.unscored', 'Unscored'),
      count: matchingEvents.length - countedEvents.length,
    },
  ] as const
  const evidenceSections = [
    {
      value: 'suspicion',
      icon: mdiShieldSearch,
      label: t('game.cheat_analysis.teams', 'Teams'),
      count: sortedSuspicionList.length,
    },
    {
      value: 'network-device',
      icon: mdiIpNetwork,
      label: t('game.cheat_analysis.tab.ip_analysis', 'Network / Device'),
      count: sortedIpAnalysis.length,
    },
    {
      value: 'abnormal-solves',
      icon: mdiGhost,
      label: t('game.cheat_analysis.tab.abnormal_solves', 'Abnormal Solves'),
      count: sortedAbnormalSolves.length,
    },
    {
      value: 'collusion',
      icon: mdiAccountGroup,
      label: t('game.cheat_analysis.tab.collusion', 'Similarity'),
      count: sortedCollusionGroups.length,
    },
    {
      value: 'identity',
      icon: mdiFingerprint,
      label: t('game.cheat_analysis.tab.identity', 'Identity Overlap'),
      count: filteredIdentityOverlaps.length,
    },
  ]
  const currentSection = evidenceSections.find((section) => section.value === activeTab) ?? evidenceSections[0]
  const categoryLabel = t('game.cheat_analysis.evidence_categories', 'Evidence categories')

  return (
    <>
      <Modal
        classNames={{ body: classes.reviewBody }}
        opened={opened}
        onClose={closeCollusionDetails}
        title={
          <Group gap="xs">
            <ThemeIcon size="sm" color="violet" variant="light" radius="sm">
              <Icon path={mdiAccountGroup} size={0.7} />
            </ThemeIcon>
            <Text fw={700}>{t('game.cheat_analysis.collusion_details', 'Solve Similarity Details')}</Text>
          </Group>
        }
        size="xl"
        centered
      >
        {selectedGroup && (
          <Stack>
            <div className={classes.comparisonFilters}>
              <Select
                label={t('game.cheat_analysis.team_a', 'Team A')}
                data={selectedGroup.teams
                  ?.filter((team) => team.participationId !== teamBId)
                  .map((team) => ({ value: team.participationId?.toString() || '', label: team.name }))}
                value={teamAId?.toString()}
                onChange={(val) => setTeamAId(val ? parseInt(val) : null)}
                searchable
              />
              <Center className={classes.similarityScore}>
                <Stack align="center" gap={0}>
                  <Text size="xl" fw={900} c={(activeComparison?.rsi ?? 0) > 0.9 ? 'alert' : 'yellow'}>
                    {activeComparison
                      ? `${(activeComparison.rsi * 100).toFixed(1)}%`
                      : t('game.cheat_analysis.not_available_short', '—')}
                  </Text>
                  <Text size="xs" c="dimmed">
                    {t('game.cheat_analysis.similarity', 'Similarity')}
                  </Text>
                  {isDrillRefreshing && activeComparison && (
                    <Text size="xs" c="dimmed" role="status" aria-live="polite">
                      {t('game.cheat_analysis.updating_comparison', 'Updating…')}
                    </Text>
                  )}
                </Stack>
              </Center>
              <Select
                label={t('game.cheat_analysis.team_b', 'Team B')}
                data={selectedGroup.teams
                  ?.filter((team) => team.participationId !== teamAId)
                  .map((team) => ({ value: team.participationId?.toString() || '', label: team.name }))}
                value={teamBId?.toString()}
                onChange={(val) => setTeamBId(val ? parseInt(val) : null)}
                searchable
              />
            </div>

            {drillError && (
              <StatusAlert
                tone="error"
                title={t('game.cheat_analysis.comparison_failed', 'Could not load this pair comparison')}
                action={
                  <Button
                    size="xs"
                    variant="default"
                    leftSection={<Icon path={mdiRefresh} size={0.65} aria-hidden />}
                    onClick={() => void retryDrill()}
                    loading={isDrillRefreshing}
                  >
                    {t('common.button.retry', 'Retry')}
                  </Button>
                }
              >
                <Text size="sm">{tryGetErrorMsg(drillError, t)}</Text>
              </StatusAlert>
            )}

            {teamAId === null || teamBId === null ? (
              <StatusAlert tone="warning" iconPath={mdiInformation}>
                {t(
                  'game.cheat_analysis.comparison_unavailable',
                  'Choose two teams with valid participation records to compare solve timing.'
                )}
              </StatusAlert>
            ) : isDrilling && !activeComparison ? (
              <LoadingState
                height={400}
                label={t('game.cheat_analysis.loading_comparison', 'Loading pair comparison')}
              />
            ) : !drillError && activeComparison?.details && activeComparison.details.length > 0 ? (
              <ScrollArea
                {...tableScrollProps}
                className={classes.teamScroll}
                viewportProps={{
                  role: 'region',
                  tabIndex: 0,
                  'aria-label': t('game.cheat_analysis.comparison_scroll_region', 'Pair comparison results'),
                }}
              >
                <Table className={classes.comparisonTable} highlightOnHover stickyHeader>
                  <AccessibleTableCaption>
                    {t('game.cheat_analysis.pair_comparison_caption', 'Solve timing comparison between two teams')}
                  </AccessibleTableCaption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col" w="14rem">
                        {t('common.label.challenge', 'Challenge')}
                      </Table.Th>
                      <Table.Th scope="col" w="11rem">
                        {t('game.cheat_analysis.time_a', 'Time A')}
                      </Table.Th>
                      <Table.Th scope="col" w="11rem">
                        {t('game.cheat_analysis.time_b', 'Time B')}
                      </Table.Th>
                      <Table.Th scope="col" w="8rem">
                        {t('game.cheat_analysis.time_diff', 'Diff')}
                      </Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {activeComparison.details.map((solve: SequenceSuspectDetail, idx: number) => (
                      <Table.Tr
                        key={`${solve.challengeName ?? 'challenge'}:${solve.timeA ?? 'a'}:${solve.timeB ?? 'b'}:${idx}`}
                      >
                        <Table.Td fw={500}>{solve.challengeName || t('common.label.unknown', 'Unknown')}</Table.Td>
                        <Table.Td ff="monospace" fz="sm">
                          <span className={classes.compareLabel}>{t('game.cheat_analysis.time_a', 'Time A')} </span>
                          {fmtAbsTime(solve.timeA, locale, 'MM-DD HH:mm:ss')}
                        </Table.Td>
                        <Table.Td ff="monospace" fz="sm">
                          <span className={classes.compareLabel}>{t('game.cheat_analysis.time_b', 'Time B')} </span>
                          {fmtAbsTime(solve.timeB, locale, 'MM-DD HH:mm:ss')}
                        </Table.Td>
                        <Table.Td>
                          <span className={classes.compareLabel}>{t('game.cheat_analysis.time_diff', 'Diff')} </span>
                          {solve.timeDiff == null ? (
                            '—'
                          ) : (
                            <Badge
                              variant="light"
                              color={
                                (solve.timeDiff ?? 0) < 60 ? 'alert' : (solve.timeDiff ?? 0) < 300 ? 'yellow' : 'gray'
                              }
                            >
                              {solve.timeDiff.toFixed(0)}s
                            </Badge>
                          )}
                        </Table.Td>
                      </Table.Tr>
                    ))}
                  </Table.Tbody>
                </Table>
              </ScrollArea>
            ) : !drillError ? (
              <Card withBorder padding="sm">
                <ReadableDetails details={selectedGroup.details} />
                <Text size="xs" c="dimmed" mt="xs">
                  {t('game.cheat_analysis.common_solves', 'Common Solves')}: {selectedGroup.commonSolves?.join(', ')}
                </Text>
              </Card>
            ) : null}
          </Stack>
        )}
      </Modal>

      <Modal
        classNames={{ body: classes.reviewBody }}
        opened={susOpened}
        onClose={closeSuspicionDetails}
        title={
          <Group gap="xs" className={classes.reviewTitle}>
            <Icon path={mdiShieldSearch} size={1} aria-hidden />
            <Text fw={700}>{t('game.cheat_analysis.team_review', 'Team review')}</Text>
            <Text span c="dimmed" aria-hidden>
              {' '}
              /{' '}
            </Text>
            <Text fw={700}>{selectedSuspicion?.teamName || t('common.label.unknown', 'Unknown')}</Text>
            {selectedSuspicion?.teamId != null && (
              <Text size="sm" ff="monospace" c="dimmed">
                #{selectedSuspicion.teamId}
              </Text>
            )}
          </Group>
        }
        size="min(96rem, calc(100vw - 1rem))"
        xOffset="0.5rem"
        yOffset="0.5rem"
        centered
      >
        {selectedSuspicion && (
          <Stack gap="sm" key={selectedSuspicion.participationId ?? selectedSuspicion.teamId}>
            <section
              className={classes.scoreSummary}
              aria-label={t('game.cheat_analysis.score_breakdown', 'Suspicion score breakdown')}
            >
              <Group gap="xs" className={classes.scoreTotal}>
                <Metric label={t('game.cheat_analysis.score', 'Score')} value={selectedSuspicion.score ?? 0} />
                <Badge color={bandMeta(selectedSuspicion.band).color} variant="light" className={classes.bandBadge}>
                  {t(
                    `game.cheat_analysis.band.${selectedSuspicion.band ?? 'clean'}`,
                    bandMeta(selectedSuspicion.band).label
                  )}
                </Badge>
              </Group>
              <div className={classes.totals}>
                <Metric label={t('game.cheat_analysis.tier.hard', 'Hard')} value={selectedSuspicion.hard ?? 0} />
                <Metric
                  label={t('game.cheat_analysis.corroboration', 'Corroboration')}
                  value={selectedSuspicion.corroboration ?? 0}
                />
                <Metric label={t('game.cheat_analysis.tier.strong', 'Strong')} value={selectedSuspicion.strong ?? 0} />
                <Metric
                  label={t('game.cheat_analysis.tier.behavioral', 'Behavioral')}
                  value={selectedSuspicion.behavioral ?? 0}
                />
              </div>
              {selectedSuspicion.participationId != null && (
                <Button
                  variant="default"
                  size="xs"
                  leftSection={<Icon path={mdiFlagVariant} size={0.8} aria-hidden />}
                  onClick={() => {
                    if (selectedSuspicion.participationId == null) return
                    onShowIncidents({
                      participationId: selectedSuspicion.participationId,
                      name: selectedSuspicion.teamName || t('common.label.unknown', 'Unknown'),
                    })
                  }}
                >
                  {t('game.cheat_analysis.incidents', 'Flag incidents')}
                </Button>
              )}
            </section>
            <StatusAlert
              tone="info"
              title={t('game.cheat_analysis.triage_not_verdict', 'This score is triage, not a verdict')}
            >
              <Text size="sm">
                {t(
                  'game.cheat_analysis.triage_not_verdict_detail',
                  'Check the source records before acting. Only verified direct evidence can stand alone. Network and identity signals add no points on their own.'
                )}
              </Text>
            </StatusAlert>
            <Tabs defaultValue="events" keepMounted>
              <Tabs.List
                className={classes.reviewTabs}
                aria-label={t('game.cheat_analysis.team_review', 'Team review')}
              >
                <Tabs.Tab
                  value="events"
                  rightSection={<span className={classes.count}>{selectedSuspicion.events?.length ?? 0}</span>}
                >
                  {t('game.cheat_analysis.evidence_scroll_region', 'Evidence events')}
                </Tabs.Tab>
                {canManageParticipations && selectedSuspicion.participationId != null && (
                  <Tabs.Tab value="findings">{t('game.cheat_analysis.findings', 'Related findings')}</Tabs.Tab>
                )}
              </Tabs.List>
              <Tabs.Panel value="events" pt="sm">
                <div className={classes.eventToolbar}>
                  <div
                    className={classes.eventScopes}
                    role="group"
                    aria-label={t('game.cheat_analysis.score_contribution', 'Score contribution')}
                  >
                    {scopes.map(({ value, label, count }) => (
                      <UnstyledButton
                        key={value}
                        className={classes.bandFilter}
                        aria-pressed={eventScope === value}
                        onClick={() => {
                          setEventScope(value)
                          setReviewEventId(null)
                        }}
                      >
                        <span className={classes.bandLabel}>{label}</span>
                        <span className={classes.count}>{count}</span>
                      </UnstyledButton>
                    ))}
                  </div>
                  <VisuallyHidden role="status" aria-atomic="true">
                    {t('game.cheat_analysis.result_count', '{{shown}} of {{total}} records', {
                      shown: visibleEvents.length,
                      total: selectedSuspicion.events?.length ?? 0,
                    })}
                  </VisuallyHidden>
                  {(eventTypes.length > 1 || eventType) && (
                    <Select
                      aria-label={t('game.cheat_analysis.signal', 'Signal')}
                      placeholder={t('game.cheat_analysis.all_signals', 'All signals')}
                      data={eventTypes}
                      value={eventType}
                      onChange={(type) => {
                        setEventType(type)
                        setReviewEventId(null)
                      }}
                      clearable
                      searchable
                      nothingFoundMessage={t('game.cheat_analysis.no_filter_matches', 'No results match these filters')}
                      maw="100%"
                    />
                  )}
                </div>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.eventScroll}
                  key={eventScope + ':' + (eventType ?? '')}
                  mah="min(60dvh, 50rem)"
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.evidence_scroll_region', 'Evidence events'),
                  }}
                >
                  <Table className={classes.eventsTable} stickyHeader>
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.evidence_events_caption', 'Evidence events for the selected team')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <Table.Th scope="col" w="6rem">
                          {t('game.cheat_analysis.event_id', 'Event ID')}
                        </Table.Th>
                        <Table.Th scope="col" w="10rem">
                          {t('game.cheat_analysis.type', 'Type')}
                        </Table.Th>
                        <Table.Th scope="col" w="9rem">
                          {t('game.cheat_analysis.tier_label', 'Tier')}
                        </Table.Th>
                        <Table.Th scope="col" w="10rem">
                          {t('game.cheat_analysis.score_contribution', 'Score contribution')}
                        </Table.Th>
                        <Table.Th scope="col" w="11rem">
                          {t('common.label.time', 'Time')}
                        </Table.Th>
                        <Table.Th scope="col">{t('game.cheat_analysis.details', 'Details')}</Table.Th>
                        <Table.Th scope="col" w="10rem">
                          {t('game.cheat_analysis.evidence_review', 'Evidence review')}
                        </Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {visibleEvents?.map((evt, idx) => {
                        const tm = tierMeta(evt.tier)
                        const contribution = evidenceContribution(evt)
                        const counted = evt.counted ?? contribution !== 0
                        const rawDelta = evt.scoreDelta ?? 0
                        const rowKey = evt.eventId ?? `${evt.type ?? 'event'}:${evt.time ?? 'time'}:${idx}`
                        return (
                          <React.Fragment key={rowKey}>
                            <Table.Tr
                              className={classes.eventRow}
                              data-selected={(evt.eventId != null && reviewEventId === evt.eventId) || undefined}
                            >
                              <Table.Td>
                                <Text size="xs" ff="monospace" c="dimmed">
                                  {evt.eventId == null ? '—' : `#${evt.eventId}`}
                                </Text>
                              </Table.Td>
                              <Table.Td>
                                <Text size="sm" fw={600}>
                                  {evt.type ? signalLabel(evt.type) : t('common.label.unknown', 'Unknown')}
                                </Text>
                              </Table.Td>
                              <Table.Td>
                                <Group gap={4} wrap="nowrap">
                                  <Badge className={classes.bandBadge} color={tm.color} variant="light">
                                    {t(`game.cheat_analysis.tier.${evt.tier ?? 'behavioral'}`, tm.label)}
                                  </Badge>
                                  {!counted && evt.tier !== 'context' && (
                                    <Text size="xs" c="dimmed">
                                      {t('game.cheat_analysis.capped', 'capped')}
                                    </Text>
                                  )}
                                </Group>
                              </Table.Td>
                              <Table.Td>
                                <Tooltip
                                  withArrow
                                  label={
                                    counted
                                      ? t(
                                          'game.cheat_analysis.score_applied_detail',
                                          'Raw rule weight: {{raw}}. Applied after caps: {{applied}}.',
                                          { raw: rawDelta, applied: contribution }
                                        )
                                      : t(
                                          'game.cheat_analysis.score_not_applied_detail',
                                          'Raw rule weight: {{raw}}. This event did not add points.',
                                          { raw: rawDelta }
                                        )
                                  }
                                >
                                  <Text
                                    size="sm"
                                    ff="monospace"
                                    fw={counted ? 700 : 500}
                                    c={counted ? undefined : 'dimmed'}
                                  >
                                    {counted
                                      ? `${contribution > 0 ? '+' : ''}${contribution}`
                                      : t('game.cheat_analysis.not_counted_score', '0 (not counted)')}
                                  </Text>
                                </Tooltip>
                              </Table.Td>
                              <Table.Td fz="xs" ff="monospace">
                                {fmtAbsTime(evt.time, locale, 'MM-DD HH:mm:ss')}
                              </Table.Td>
                              <Table.Td>
                                <ReadableDetails details={evt.details} />
                              </Table.Td>
                              <Table.Td>
                                <Button
                                  size="xs"
                                  variant={evt.eventId != null && reviewEventId === evt.eventId ? 'filled' : 'default'}
                                  disabled={evt.eventId == null}
                                  aria-label={
                                    evt.eventId != null
                                      ? [
                                          reviewEventId === evt.eventId
                                            ? t('common.action.hide', 'Hide')
                                            : t('game.cheat_analysis.review_evidence', 'Review evidence'),
                                          '#' + evt.eventId,
                                        ].join(' ')
                                      : undefined
                                  }
                                  onClick={() =>
                                    evt.eventId != null &&
                                    setReviewEventId((current) =>
                                      current === evt.eventId ? null : (evt.eventId ?? null)
                                    )
                                  }
                                  aria-expanded={evt.eventId != null && reviewEventId === evt.eventId}
                                >
                                  {evt.eventId != null && reviewEventId === evt.eventId
                                    ? t('common.action.hide', 'Hide')
                                    : t('game.cheat_analysis.review_evidence', 'Review evidence')}
                                </Button>
                              </Table.Td>
                            </Table.Tr>
                            {evt.eventId != null && reviewEventId === evt.eventId && (
                              <Table.Tr>
                                <Table.Td colSpan={7}>
                                  <SuspicionEvidenceReviewPanel gameId={gameId} eventId={evt.eventId} />
                                </Table.Td>
                              </Table.Tr>
                            )}
                          </React.Fragment>
                        )
                      })}
                      {!visibleEvents?.length && (
                        <Table.Tr>
                          <Table.Td colSpan={7}>
                            <Text size="sm" c="dimmed" ta="center" py="md">
                              {eventType || eventScope !== 'all'
                                ? t('game.cheat_analysis.no_filter_matches', 'No results match these filters')
                                : t('game.cheat_analysis.no_evidence_events', 'No event details are available.')}
                            </Text>
                            {(eventType || eventScope !== 'all') && (
                              <Center>
                                <Button
                                  size="xs"
                                  variant="default"
                                  onClick={() => {
                                    setEventScope('all')
                                    setEventType(null)
                                    setReviewEventId(null)
                                  }}
                                >
                                  {t('common.workspace.reset_filters', 'Reset filters')}
                                </Button>
                              </Center>
                            )}
                          </Table.Td>
                        </Table.Tr>
                      )}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
              </Tabs.Panel>
              {canManageParticipations && selectedSuspicion.participationId != null && (
                <Tabs.Panel value="findings" pt="sm">
                  <FusedEvidencePanel
                    key={selectedSuspicion.participationId}
                    gameId={gameId}
                    participationId={selectedSuspicion.participationId}
                  />
                </Tabs.Panel>
              )}
            </Tabs>
          </Stack>
        )}
      </Modal>

      <Paper withBorder radius="lg" className={classes.workspace}>
        <Tabs value={activeTab} onChange={setActiveTab} keepMounted={false}>
          <div data-layout-section="cheat-evidence-tabs" data-max-layout-rows="1">
            <Menu shadow="md" width={260}>
              <Menu.Target>
                <UnstyledButton
                  className={classes.categoryPicker}
                  aria-label={[categoryLabel, currentSection.label, currentSection.count].join(' · ')}
                >
                  <Icon path={currentSection.icon} size={0.85} aria-hidden />
                  <span>{currentSection.label}</span>
                  <span className={classes.count}>{currentSection.count}</span>
                  <Icon path={mdiChevronDown} size={0.85} aria-hidden />
                </UnstyledButton>
              </Menu.Target>
              <Menu.Dropdown>
                <Menu.Label>{categoryLabel}</Menu.Label>
                {evidenceSections.map(({ value, icon, label, count }) => (
                  <Menu.Item
                    key={value}
                    aria-current={value === activeTab ? 'true' : undefined}
                    leftSection={<Icon path={icon} size={0.8} aria-hidden />}
                    rightSection={<span className={classes.count}>{count}</span>}
                    className={classes.categoryOption}
                    onClick={() => setActiveTab(value)}
                  >
                    {label}
                  </Menu.Item>
                ))}
              </Menu.Dropdown>
            </Menu>
            <Tabs.List ref={evidenceTabsRef} className={classes.innerTabList} aria-label={categoryLabel}>
              {evidenceSections.map(({ value, icon, label, count }) => (
                <Tabs.Tab
                  key={value}
                  value={value}
                  leftSection={<Icon path={icon} size={0.75} aria-hidden />}
                  rightSection={<span className={classes.count}>{count}</span>}
                >
                  {label}
                </Tabs.Tab>
              ))}
            </Tabs.List>
          </div>

          <div className={classes.toolbar}>
            <SmartSearch
              searchRef={searchRef}
              value={globalSearch}
              onChange={setGlobalSearch}
              placeholder={
                activeTab === 'suspicion'
                  ? t('game.cheat_analysis.search_hint', 'Team, signal or @filter')
                  : t('game.cheat_analysis.search_placeholder', 'Search or type @ for filters…')
              }
              filterDefs={GLOBAL_FILTER_DEFS}
            />
            {activeTab === 'suspicion' && (
              <>
                <Button
                  variant="default"
                  className={classes.filterToggle}
                  leftSection={<Icon path={mdiFilterVariant} size={0.8} aria-hidden />}
                  aria-controls={`${filtersId} ${filtersId}-bands`}
                  aria-expanded={showFilters}
                  onClick={() => setShowFilters((open) => !open)}
                >
                  {t('common.workspace.filters', 'Filters')}
                  {hasTeamFilters && ` (${Object.values(filters).filter(Boolean).length})`}
                </Button>
                <div id={filtersId} className={classes.filters} data-expanded={showFilters || undefined}>
                  <Select
                    label={t('game.cheat_analysis.signal', 'Signal')}
                    placeholder={t('game.cheat_analysis.all_signals', 'All signals')}
                    data={queue.signals}
                    value={filters.signal}
                    onChange={(signal) => setFilters((current) => ({ ...current, signal }))}
                    clearable
                    searchable
                    nothingFoundMessage={t('game.cheat_analysis.no_filter_matches', 'No results match these filters')}
                  />
                  <Select
                    label={t('admin.label.participation_status', 'Status')}
                    placeholder={t('game.cheat_analysis.all_statuses', 'All statuses')}
                    data={Array.from(statusMap, ([value, meta]) => ({ value, label: meta.title }))}
                    value={filters.status}
                    onChange={(value) => {
                      const status = Array.from(statusMap.keys()).find((key) => key === value) ?? null
                      setFilters((current) => ({ ...current, status }))
                    }}
                    clearable
                  />
                </div>
              </>
            )}
            {refinement && (
              <>
                <Button
                  variant="default"
                  className={classes.refineToggle}
                  leftSection={<Icon path={mdiFilterVariant} size={0.8} aria-hidden />}
                  aria-expanded={refining}
                  aria-controls={`${filtersId}-refine`}
                  onClick={() => {
                    if (refining) {
                      refinement.onChange('')
                      setRefineTab(null)
                      searchRef.current?.focus()
                    } else {
                      setRefineTab(activeTab)
                    }
                  }}
                >
                  {refinement.value
                    ? t('game.cheat_analysis.clear_refine', 'Clear refinement')
                    : t('game.cheat_analysis.refine', 'Refine this list')}
                </Button>
                <div id={`${filtersId}-refine`} className={classes.refineField} hidden={!refining}>
                  {refining && (
                    <SmartSearch
                      key={activeTab}
                      value={refinement.value}
                      onChange={refinement.onChange}
                      placeholder={t('game.cheat_analysis.search_placeholder', 'Search or type @ for filters…')}
                      filterDefs={refinement.defs}
                    />
                  )}
                </div>
              </>
            )}
            <Button
              variant="subtle"
              className={classes.reset}
              leftSection={<Icon path={mdiFilterRemoveOutline} size={0.75} aria-hidden />}
              onClick={resetFilters}
              disabled={!isFiltered}
            >
              {t('common.workspace.reset_filters', 'Reset filters')}
            </Button>
          </div>

          <Tabs.Panel value="suspicion">
            <div
              className={classes.summaryGrid}
              id={`${filtersId}-bands`}
              data-expanded={showFilters || undefined}
              role="group"
              aria-label={t('game.cheat_analysis.risk', 'Risk')}
              data-layout-section="cheat-summary"
              data-min-block-gap="8"
            >
              {[null, ...reviewBands].map((band) => {
                const meta = band ? bandMeta(band) : null
                const selected = filters.band === band
                return (
                  <UnstyledButton
                    key={band ?? 'all'}
                    className={classes.bandFilter}
                    aria-pressed={selected}
                    title={meta ? t(`game.cheat_analysis.band_desc.${band}`, meta.desc) : undefined}
                    onClick={() => setFilters((current) => ({ ...current, band: selected ? null : band }))}
                  >
                    <span className={classes.bandLabel}>
                      {meta && (
                        <span
                          aria-hidden
                          className={classes.dot}
                          style={{ backgroundColor: `var(--mantine-color-${meta.color}-6)` }}
                        />
                      )}
                      {meta
                        ? t(`game.cheat_analysis.band.${band}`, meta.label)
                        : t('game.cheat_analysis.all_teams', 'All teams')}
                    </span>
                    <span className={classes.count}>{band ? (queue.counts.get(band) ?? 0) : queue.total}</span>
                  </UnstyledButton>
                )
              })}
            </div>
            <Group justify="space-between" mb="xs" gap="xs">
              <Title order={3} size="h4">
                {t('game.cheat_analysis.team_review', 'Team review')}
              </Title>
              <Text size="sm" c="dimmed" role="status" aria-atomic="true">
                {t('game.cheat_analysis.team_count', '{{shown}} of {{total}} teams', {
                  shown: sortedSuspicionList.length,
                  total: report?.suspicionList?.length ?? 0,
                })}
              </Text>
            </Group>
            {!showFilters && hasTeamFilters && (
              <Text className={classes.filterSummary} size="xs" c="dimmed" mb="xs">
                {[
                  filters.band && t(`game.cheat_analysis.band.${filters.band}`, bandMeta(filters.band).label),
                  filters.signal && signalLabel(filters.signal),
                  filters.status && statusMap.get(filters.status)?.title,
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </Text>
            )}
            {sortedSuspicionList.length > 0 ? (
              <>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.teamScroll}
                  key={suspPage}
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.suspicion_scroll_region', 'Suspicion rankings'),
                  }}
                >
                  <Table
                    className={classes.teamTable}
                    horizontalSpacing="sm"
                    verticalSpacing="xs"
                    highlightOnHover
                    stickyHeader
                  >
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.suspicion_table_caption', 'Team suspicion and participation status')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <ThSort
                          sorted={suspSort.key === 'teamName'}
                          reversed={suspSort.direction === 'desc'}
                          onSort={() => handleSort(setSuspSort, suspSort, 'teamName')}
                        >
                          {t('common.label.team', 'Team')}
                        </ThSort>
                        <ThSort
                          sorted={suspSort.key === 'band'}
                          reversed={suspSort.direction === 'desc'}
                          onSort={() => handleSort(setSuspSort, suspSort, 'band')}
                        >
                          {t('game.cheat_analysis.risk', 'Risk')}
                        </ThSort>
                        <ThSort
                          sorted={suspSort.key === 'score'}
                          reversed={suspSort.direction === 'desc'}
                          onSort={() => handleSort(setSuspSort, suspSort, 'score')}
                        >
                          {t('game.cheat_analysis.score', 'Score')}
                        </ThSort>
                        <Table.Th scope="col">{t('game.cheat_analysis.latest_signal', 'Latest signal')}</Table.Th>
                        <Table.Th scope="col">{t('admin.label.participation_status', 'Status')}</Table.Th>
                        <Table.Th scope="col">
                          <VisuallyHidden>{t('game.cheat_analysis.view', 'View')}</VisuallyHidden>
                        </Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {paginatedSuspicionList.map((item, index) => (
                        <SuspicionRow
                          key={item.participationId ?? `${item.teamId ?? 'team'}:${item.teamName ?? index}`}
                          item={item}
                          signal={filters.signal}
                          statusMap={statusMap}
                          canManageParticipations={canManageParticipations}
                          isChanging={changingParticipationId === item.participationId}
                          onStatusChange={handleStatusChange}
                          onView={handleViewSuspicion}
                        />
                      ))}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
                {sortedSuspicionList.length > ITEMS_PER_PAGE && (
                  <Group justify="center" mt="md">
                    <ResultPagination
                      label={t('game.cheat_analysis.suspicion_scroll_region', 'Suspicion rankings')}
                      total={Math.ceil(sortedSuspicionList.length / ITEMS_PER_PAGE)}
                      value={suspPage}
                      onChange={setSuspPage}
                    />
                  </Group>
                )}
              </>
            ) : (
              <AnalysisEmptyState
                filtered={Boolean(globalSearch.trim() || hasTeamFilters)}
                description={t(
                  'game.cheat_analysis.no_suspicion',
                  'No suspicion signals were recorded in this report snapshot.'
                )}
                onClearFilters={resetFilters}
              />
            )}
          </Tabs.Panel>

          <Tabs.Panel value="network-device">
            <AnalysisHeading
              title={t('game.cheat_analysis.ip_scroll_region', 'Network and device signals')}
              shown={sortedIpAnalysis.length}
              total={report?.ipAnalysis?.length ?? 0}
            />
            {sortedIpAnalysis.length > 0 ? (
              <>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.teamScroll}
                  key={ipPage}
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.ip_scroll_region', 'Network and device signals'),
                  }}
                >
                  <Table
                    className={classes.signalTable}
                    data-section="network"
                    horizontalSpacing="sm"
                    verticalSpacing="xs"
                    highlightOnHover
                    stickyHeader
                  >
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.ip_table_caption', 'IP and identity anomalies by team')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <ThSort
                          sorted={ipSort.key === 'teamName'}
                          reversed={ipSort.direction === 'desc'}
                          onSort={() => handleSort(setIpSort, ipSort, 'teamName')}
                          w="11rem"
                        >
                          {t('common.label.team', 'Team')}
                        </ThSort>
                        <ThSort
                          sorted={ipSort.key === 'type'}
                          reversed={ipSort.direction === 'desc'}
                          onSort={() => handleSort(setIpSort, ipSort, 'type')}
                          w="11rem"
                        >
                          {t('game.cheat_analysis.type', 'Type')}
                        </ThSort>
                        <ThSort
                          sorted={ipSort.key === 'ip'}
                          reversed={ipSort.direction === 'desc'}
                          onSort={() => handleSort(setIpSort, ipSort, 'ip')}
                          w="12rem"
                        >
                          {t('game.cheat_analysis.ip', 'IP')}
                        </ThSort>
                        <ThSort
                          sorted={ipSort.key === 'time'}
                          reversed={ipSort.direction === 'desc'}
                          onSort={() => handleSort(setIpSort, ipSort, 'time')}
                          w="9rem"
                        >
                          {t('common.label.time', 'Time')}
                        </ThSort>
                        <Table.Th scope="col">{t('game.cheat_analysis.details', 'Details')}</Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {paginatedIpAnalysis.map((item, index) => (
                        <IpAnalysisRow
                          key={`${item.teamId ?? 'team'}:${item.type ?? 'type'}:${item.time ?? 'time'}:${item.ip ?? index}`}
                          item={item}
                          locale={locale}
                          team={item.teamId != null ? teamsById.get(item.teamId) : undefined}
                          onView={handleViewSuspicion}
                        />
                      ))}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
                {sortedIpAnalysis.length > ITEMS_PER_PAGE && (
                  <Group justify="center" mt="md">
                    <ResultPagination
                      label={t('game.cheat_analysis.ip_scroll_region', 'Network and device signals')}
                      total={Math.ceil(sortedIpAnalysis.length / ITEMS_PER_PAGE)}
                      value={ipPage}
                      onChange={setIpPage}
                    />
                  </Group>
                )}
              </>
            ) : (
              <AnalysisEmptyState
                filtered={Boolean(globalSearch.trim() || ipSearch.trim())}
                description={t(
                  'game.cheat_analysis.no_network',
                  'No network or device correlation signals were recorded in this report snapshot.'
                )}
                onClearFilters={resetFilters}
              />
            )}
          </Tabs.Panel>

          <Tabs.Panel value="abnormal-solves">
            <AnalysisHeading
              title={t('game.cheat_analysis.solve_scroll_region', 'Abnormal solve signals')}
              shown={sortedAbnormalSolves.length}
              total={report?.abnormalSolves?.length ?? 0}
            />
            {sortedAbnormalSolves.length > 0 ? (
              <>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.teamScroll}
                  key={solvePage}
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.solve_scroll_region', 'Abnormal solve signals'),
                  }}
                >
                  <Table
                    className={classes.signalTable}
                    data-section="solves"
                    horizontalSpacing="sm"
                    verticalSpacing="xs"
                    highlightOnHover
                    stickyHeader
                  >
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.solve_table_caption', 'Abnormal challenge solve activity')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <ThSort
                          sorted={solveSort.key === 'teamName'}
                          reversed={solveSort.direction === 'desc'}
                          onSort={() => handleSort(setSolveSort, solveSort, 'teamName')}
                          w="11rem"
                        >
                          {t('common.label.team', 'Team')}
                        </ThSort>
                        <ThSort
                          sorted={solveSort.key === 'challengeName'}
                          reversed={solveSort.direction === 'desc'}
                          onSort={() => handleSort(setSolveSort, solveSort, 'challengeName')}
                          w="13rem"
                        >
                          {t('common.label.challenge', 'Challenge')}
                        </ThSort>
                        <ThSort
                          sorted={solveSort.key === 'type'}
                          reversed={solveSort.direction === 'desc'}
                          onSort={() => handleSort(setSolveSort, solveSort, 'type')}
                          w="9rem"
                        >
                          {t('game.cheat_analysis.type', 'Type')}
                        </ThSort>
                        <Table.Th scope="col">{t('game.cheat_analysis.details', 'Details')}</Table.Th>
                        <ThSort
                          sorted={solveSort.key === 'solveTime'}
                          reversed={solveSort.direction === 'desc'}
                          onSort={() => handleSort(setSolveSort, solveSort, 'solveTime')}
                          w="9rem"
                        >
                          {t('common.label.time', 'Time')}
                        </ThSort>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {paginatedAbnormalSolves.map((item, index) => (
                        <AbnormalSolveRow
                          key={`${item.teamId ?? 'team'}:${item.challengeId ?? 'challenge'}:${item.type ?? 'type'}:${item.solveTime ?? index}`}
                          item={item}
                          locale={locale}
                          team={item.teamId != null ? teamsById.get(item.teamId) : undefined}
                          onView={handleViewSuspicion}
                        />
                      ))}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
                {sortedAbnormalSolves.length > ITEMS_PER_PAGE && (
                  <Group justify="center" mt="md">
                    <ResultPagination
                      label={t('game.cheat_analysis.solve_scroll_region', 'Abnormal solve signals')}
                      total={Math.ceil(sortedAbnormalSolves.length / ITEMS_PER_PAGE)}
                      value={solvePage}
                      onChange={setSolvePage}
                    />
                  </Group>
                )}
              </>
            ) : (
              <AnalysisEmptyState
                filtered={Boolean(globalSearch.trim() || solveSearch.trim())}
                description={t(
                  'game.cheat_analysis.no_solves',
                  'No abnormal-solve signals were recorded in this report snapshot.'
                )}
                onClearFilters={resetFilters}
              />
            )}
          </Tabs.Panel>

          <Tabs.Panel value="collusion">
            <AnalysisHeading
              title={t('game.cheat_analysis.card.collusion_groups', 'Similarity groups')}
              shown={sortedCollusionGroups.length}
              total={report?.collusionGroups?.length ?? 0}
            />
            {sortedCollusionGroups.length > 0 ? (
              <>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.teamScroll}
                  key={collusionPage}
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.collusion_scroll_region', 'Collusion similarity groups'),
                  }}
                >
                  <Table
                    className={classes.signalTable}
                    data-section="similarity"
                    horizontalSpacing="sm"
                    verticalSpacing="xs"
                    highlightOnHover
                    stickyHeader
                  >
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.collusion_table_caption', 'Team solve-timing similarity groups')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <Table.Th scope="col" w="14rem">
                          {t('game.cheat_analysis.teams', 'Teams')}
                        </Table.Th>
                        <ThSort
                          sorted={collusionSort.key === 'averageRsi'}
                          reversed={collusionSort.direction === 'desc'}
                          onSort={() => handleSort(setCollusionSort, collusionSort, 'averageRsi')}
                          w="12rem"
                        >
                          {t('game.cheat_analysis.similarity', 'Similarity')}
                        </ThSort>
                        <Table.Th scope="col" w="14rem">
                          {t('game.cheat_analysis.common_solves', 'Common Solves')}
                        </Table.Th>
                        <Table.Th scope="col">{t('game.cheat_analysis.details', 'Details')}</Table.Th>
                        <Table.Th scope="col" w="8rem" style={{ textAlign: 'center' }}>
                          <VisuallyHidden>{t('game.cheat_analysis.view', 'View')}</VisuallyHidden>
                        </Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {paginatedCollusionGroups.map((item, index) => (
                        <CollusionGroupRow
                          key={`${item.teams?.map((team) => team.participationId ?? team.id).join(':') ?? 'group'}:${item.commonSolves?.join(':') ?? item.averageRsi ?? index}`}
                          item={item}
                          onView={handleViewDetails}
                        />
                      ))}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
                {sortedCollusionGroups.length > ITEMS_PER_PAGE && (
                  <Group justify="center" mt="md">
                    <ResultPagination
                      label={t('game.cheat_analysis.collusion_scroll_region', 'Collusion similarity groups')}
                      total={Math.ceil(sortedCollusionGroups.length / ITEMS_PER_PAGE)}
                      value={collusionPage}
                      onChange={setCollusionPage}
                    />
                  </Group>
                )}
              </>
            ) : (
              <AnalysisEmptyState
                filtered={Boolean(globalSearch.trim() || collusionSearch.trim())}
                description={t(
                  'game.cheat_analysis.no_collusion',
                  'No solve-timing similarity groups were recorded in this report snapshot.'
                )}
                onClearFilters={resetFilters}
              />
            )}
          </Tabs.Panel>

          <Tabs.Panel value="identity">
            <AnalysisHeading
              title={t('game.cheat_analysis.tab.identity', 'Identity overlap')}
              shown={filteredIdentityOverlaps.length}
              total={report?.identityOverlaps?.length ?? 0}
            />
            <Text size="xs" c="dimmed" mb="md">
              {t(
                'game.cheat_analysis.identity_note',
                'A masked fingerprint or IP correlated with multiple teams. These non-scoring signals are probabilistic: shared devices, browser privacy settings, proxies, campus networks, and carrier NAT can all create overlap. Review alongside other evidence.'
              )}
            </Text>
            {filteredIdentityOverlaps.length > 0 ? (
              <>
                <ScrollArea
                  {...tableScrollProps}
                  className={classes.teamScroll}
                  key={identityPage}
                  viewportProps={{
                    role: 'region',
                    tabIndex: 0,
                    'aria-label': t('game.cheat_analysis.identity_scroll_region', 'Identity overlap signals'),
                  }}
                >
                  <Table
                    className={classes.signalTable}
                    data-section="identity"
                    horizontalSpacing="sm"
                    verticalSpacing="xs"
                    highlightOnHover
                    stickyHeader
                  >
                    <AccessibleTableCaption>
                      {t('game.cheat_analysis.identity_table_caption', 'Cross-team browser fingerprint and IP overlap')}
                    </AccessibleTableCaption>
                    <Table.Thead>
                      <Table.Tr>
                        <Table.Th scope="col" w="11rem">
                          {t('game.cheat_analysis.identity_kind', 'Kind')}
                        </Table.Th>
                        <Table.Th scope="col" w="14rem">
                          {t('game.cheat_analysis.identity_value', 'Masked value')}
                        </Table.Th>
                        <Table.Th scope="col" w="5rem" style={{ textAlign: 'center' }}>
                          {t('game.cheat_analysis.identity_teams', 'Teams')}
                        </Table.Th>
                        <Table.Th scope="col">{t('common.label.team', 'Team')}</Table.Th>
                      </Table.Tr>
                    </Table.Thead>
                    <Table.Tbody>
                      {paginatedIdentityOverlaps.map((ov: IdentityOverlapResult, idx: number) => (
                        <Table.Tr key={`${ov.kind ?? 'kind'}:${ov.value ?? 'value'}:${ov.teamNames?.join(':') ?? idx}`}>
                          <Table.Td>
                            <Badge
                              className={classes.bandBadge}
                              variant="light"
                              color="gray"
                              leftSection={
                                <Icon path={ov.kind === 'fingerprint' ? mdiFingerprint : mdiIpNetwork} size={0.45} />
                              }
                            >
                              {ov.kind === 'fingerprint'
                                ? t('game.cheat_analysis.identity_fingerprint', 'Fingerprint')
                                : t('game.cheat_analysis.identity_ip', 'IP')}
                            </Badge>
                          </Table.Td>
                          <Table.Td>
                            <Text ff="monospace" fz="xs" style={{ wordBreak: 'break-all' }}>
                              {ov.value}
                            </Text>
                          </Table.Td>
                          <Table.Td style={{ textAlign: 'center' }}>
                            <Text size="sm" fw={600} ff="monospace">
                              <span className={classes.compactLabel}>{t('game.cheat_analysis.teams', 'Teams')} </span>
                              {ov.teamCount ?? '—'}
                            </Text>
                          </Table.Td>
                          <Table.Td>
                            <Text size="sm">{(ov.teamNames ?? []).join(', ')}</Text>
                          </Table.Td>
                        </Table.Tr>
                      ))}
                    </Table.Tbody>
                  </Table>
                </ScrollArea>
                {filteredIdentityOverlaps.length > ITEMS_PER_PAGE && (
                  <Group justify="center" mt="md">
                    <ResultPagination
                      label={t('game.cheat_analysis.identity_scroll_region', 'Identity overlap signals')}
                      total={Math.ceil(filteredIdentityOverlaps.length / ITEMS_PER_PAGE)}
                      value={identityPage}
                      onChange={setIdentityPage}
                    />
                  </Group>
                )}
              </>
            ) : (
              <AnalysisEmptyState
                filtered={Boolean(globalSearch.trim())}
                description={t(
                  'game.cheat_analysis.no_identity_overlap',
                  'No cross-team identity overlap signals were recorded in this report snapshot.'
                )}
                onClearFilters={resetFilters}
              />
            )}
          </Tabs.Panel>
        </Tabs>
      </Paper>
    </>
  )
}
