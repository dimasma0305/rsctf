import { Badge, Button, Group, Select, Stack, Text, Title } from '@mantine/core'
import { type ReactNode, useMemo, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { RetryButton } from '@Components/ui/RetryButton'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { useLanguage } from '@Utils/I18n'
import { tryGetErrorMsg } from '@Utils/Shared'
import { useGameScoreboardRead } from '@Hooks/useGame'
import { type AiChatLinkRecord, ChallengeType } from '@Api'
import classes from './MonitorRecords.module.css'

const jeopardyTypes: ReadonlySet<ChallengeType> = new Set([
  ChallengeType.StaticAttachment,
  ChallengeType.StaticContainer,
  ChallengeType.DynamicAttachment,
  ChallengeType.DynamicContainer,
])

type RecordIdentity = Pick<AiChatLinkRecord, 'challengeId' | 'challengeTitle' | 'category' | 'teamName'>

interface RecordFiltersProps {
  gameId: number
  items?: RecordIdentity[]
  challenge: string | null
  onChallengeChange: (id: string | null) => void
  reset?: () => void
  label: string
  placeholder: string
  noMatch: string
  children?: ReactNode
}

export function RecordFilters({
  gameId,
  items,
  challenge,
  onChallengeChange,
  reset,
  label,
  placeholder,
  noMatch,
  children,
}: RecordFiltersProps) {
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const { scoreboard } = useGameScoreboardRead(gameId)
  const input = useRef<HTMLInputElement>(null)
  const options = useMemo(() => {
    const choices = new Map<string, string>()
    for (const [category, challenges] of Object.entries(scoreboard?.challenges ?? {})) {
      for (const item of challenges) {
        if (jeopardyTypes.has(item.type)) choices.set(String(item.id), `${item.title} · ${category}`)
      }
    }
    for (const item of items ?? []) choices.set(String(item.challengeId), `${item.challengeTitle} · ${item.category}`)
    if (challenge && !choices.has(challenge)) choices.set(challenge, `#${challenge}`)
    return Array.from(choices, ([value, label]) => ({ value, label })).sort((a, b) =>
      a.label.localeCompare(b.label, locale)
    )
  }, [challenge, items, locale, scoreboard?.challenges])

  return (
    <div className={classes.filters}>
      <Select
        ref={input}
        label={label}
        placeholder={placeholder}
        data={options}
        value={challenge}
        onChange={onChallengeChange}
        searchable
        clearable
        nothingFoundMessage={noMatch}
      />
      {children}
      <Button
        variant="subtle"
        disabled={!reset}
        onClick={() => {
          reset?.()
          input.current?.focus()
        }}
      >
        {t('common.workspace.reset_filters', 'Reset filters')}
      </Button>
    </div>
  )
}

export function RecordHeading({ record, teamLabel }: { record: RecordIdentity; teamLabel: string }) {
  return (
    <Stack gap={4} className={classes.identity}>
      <Title order={3} size="h5">
        {record.challengeTitle}
      </Title>
      <Group gap="xs">
        <Badge size="sm" variant="light" tt="none">
          {record.category}
        </Badge>
        <Text size="sm" fw={600}>
          <Text span inherit c="var(--app-text-muted)">
            {teamLabel}:{' '}
          </Text>
          {record.teamName}
        </Text>
      </Group>
    </Stack>
  )
}

interface RecordResultsProps {
  label: string
  status: string
  loading: boolean
  error?: unknown
  retry: () => Promise<unknown>
  page: number
  pages: number
  onPageChange: (page: number) => void
  empty?: ReactNode
  children: ReactNode
}

export function RecordResults({
  label,
  status,
  loading,
  error,
  retry,
  page,
  pages,
  onPageChange,
  empty,
  children,
}: RecordResultsProps) {
  const { t } = useTranslation()
  const results = useRef<HTMLDivElement>(null)
  const changePage = (next: number) => {
    results.current?.focus({ preventScroll: true })
    results.current?.scrollIntoView({ block: 'start' })
    onPageChange(next)
  }
  return (
    <div ref={results} tabIndex={-1} role="region" aria-label={label} className={classes.results}>
      {error ? (
        <StatusAlert tone="error" action={<RetryButton onRetry={retry} />}>
          {tryGetErrorMsg(error, t)}
        </StatusAlert>
      ) : loading ? (
        <LoadingState showLabel />
      ) : empty ? (
        empty
      ) : (
        <>
          <Text size="sm" c="var(--app-text-muted)" role="status" aria-atomic="true">
            {status}
          </Text>
          <ul aria-label={label} className={classes.records}>
            {children}
          </ul>
        </>
      )}
      {!loading && (error || empty) && page > 1 ? (
        <Button variant="default" onClick={() => changePage(1)}>
          {t('common.pagination.first', 'First page')}
        </Button>
      ) : !loading && !error && pages > 1 ? (
        <ResultPagination
          label={t('common.pagination.label', 'Pagination')}
          value={page}
          total={pages}
          onChange={changePage}
          announce={false}
        />
      ) : null}
    </div>
  )
}
