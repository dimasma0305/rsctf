import { ActionIcon, Button, Group, Stack, Table, Text } from '@mantine/core'
import { mdiChartTimelineVariant, mdiChevronDown, mdiClockOutline, mdiDownload, mdiLockOutline, mdiRefresh } from '@mdi/js'
import { Icon } from '@mdi/react'
import classes from './AdPatchActivity.module.css'
import { createContext, Fragment, useCallback, useContext, useEffect, useRef, useState, type RefObject } from 'react'
import { downloadBlob } from '@Utils/ApiHelper'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { patchSearch, type ActivityCursor } from '@Utils/PatchActivity'
import { isAbortError, isChallengePollRetryable } from '@Utils/ChallengePolling'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import { useDebouncedValue } from '@mantine/hooks'
import { AccessibleModal } from '@Components/AccessibleModal'
import { SearchInput } from '@Components/ui/SearchInput'
import api from '@Api'

type Props = {
  gameId: number
  challengeId: number
  serviceId: number
  currentRound: number
  onSharingDelay: (ticks: number | undefined) => void
}

function PublishedZip({ gameId, challengeId, id, team, tick, number }: Pick<Props, 'gameId' | 'challengeId'> & {
  id: string; team: string; tick: number; number?: number
}) {
  const { t } = useTranslation()
  const [busy, setBusy] = useState(false)
  const label = t('game.ad.patch.download_shared', 'Download ZIP') + (number ? ` ${number}` : '')
  return (
    <Button size="xs" variant="default" loading={busy}
      aria-label={`${label} · ${team} · ${t('game.ad.patch.activity_tick', 'Tick')} ${tick}`}
      leftSection={<Icon path={mdiDownload} size={0.75} aria-hidden />}
      onClick={() => void downloadBlob(
        `published-zip:${gameId}:${challengeId}:${id}`,
        () => api.game.downloadPublishedPatch(gameId, challengeId, id),
        setBusy, t, `challenge-${challengeId}-tick-${tick}-${id}.zip`
      )}>
      {label}
    </Button>
  )
}

export function AdPatchActivity(props: Props) {
  const [cursor, setCursor] = useState<ActivityCursor>()
  const [open, setOpen] = useState(false)
  // Each page owns its request. Closing the old page must not cancel the new one.
  return <ActivityPage key={`${cursor?.afterTick ?? 0}/${cursor?.afterTeam ?? 0}`}
    {...props} cursor={cursor} setCursor={setCursor} open={open} setOpen={setOpen} />
}

function ActivityPage({ gameId, challengeId, serviceId, currentRound, onSharingDelay, cursor, setCursor, open, setOpen }: Props & {
  cursor?: ActivityCursor
  setCursor: (cursor?: ActivityCursor) => void
  open: boolean
  setOpen: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const summary = useRef<HTMLElement>(null)
  const directory = useContext(ZipDirectoryContext)
  useEffect(() => {
    if (open) summary.current?.focus({ preventScroll: true })
  }, [open])
  const seenRound = useRef(currentRound)
  const request = useCallback(
    (signal: AbortSignal) => {
      // A retry also covers any ticks missed during the outage.
      seenRound.current = currentRound
      return api.game.getTeamPatchActivity(gameId, challengeId, cursor, { signal })
    },
    [gameId, challengeId, cursor, currentRound]
  )
  const { data, error: failure, mutate, isValidating } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/patch-activity/teams/${serviceId}/${cursor?.afterTick ?? 0}/${cursor?.afterTeam ?? 0}`,
    active: true,
    request,
    refreshInterval: 0,
    // Let the shared backoff own recovery. Focus and reconnect must respect Retry-After.
    revalidateOnFocus: false,
    revalidateOnReconnect: false,
    slowRecoveryMs: 15_000,
    recoverInterruptedRead: true,
  })
  const error = isAbortError(failure) ? undefined : failure
  const failureMessage = isChallengePollRetryable(error)
    ? t('game.ad.patch.activity_recovering', 'Patch activity could not refresh. Retrying automatically.')
    : t('game.ad.patch.activity_failed', 'Could not load patch activity.')
  // Refresh the open, newest page from the existing game clock. An older
  // page stays in place when another tick starts.
  useEffect(() => {
    if (open && !cursor && currentRound !== seenRound.current && data && !error && !isValidating) {
      void mutate()
    }
  }, [open, currentRound, cursor, data, error, isValidating, mutate])

  const unavailable = data === null || [401, 403, 404].includes(httpErrorStatus(error) ?? 0)
  const named = data && !Array.isArray(data) ? data : null
  const sharing = named && named.shareDeployedZips !== false
  useEffect(() => {
    if (unavailable || (data !== undefined && !sharing)) directory?.withdraw(serviceId)
  }, [directory, serviceId, unavailable, data, sharing])
  // Reuse the event policy on the existing activity read, including an empty first page.
  useEffect(() => {
    if (unavailable || data !== undefined) onSharingDelay(!unavailable && sharing ? named.delayTicks : undefined)
  }, [unavailable, data, named, sharing, onSharingDelay])
  if (unavailable) return null
  if (!open && data === undefined && !error) return null
  const rows = Array.isArray(data)
    ? data.map(row => ({ tick: row.round, deployments: row.deployments, teamName: undefined, zips: undefined }))
    : named?.items
  const refresh = t('game.ad.patch.activity_refresh', 'Refresh activity')
  const tableName = t('game.ad.patch.activity_table', 'Successful ZIP deployments')
  return (
    <div className={classes.panel}>
      {sharing && directory && (
        <Button ref={directory.trigger} aria-haspopup="dialog" variant="default" fullWidth
          onClick={() => directory.open({
            gameId, challengeId, serviceId, challenge: named.challenge,
            // The entire published list fits in this response. Never filter a partial page locally.
            complete: !cursor && !named.next && (!error || isChallengePollRetryable(error)) ? named : undefined,
            needsRefresh: !!error || currentRound !== seenRound.current,
            onUnavailable: (refreshCounts) => {
              directory.withdraw(serviceId)
              // A ZIP-only page cannot supply counts for the full activity
              // panel. Retire that snapshot before reloading a changed policy.
              void mutate(null, { revalidate: refreshCounts }).catch(() => undefined)
            },
          })}
          leftSection={<Icon path={mdiDownload} size={0.85} aria-hidden />}>
          {t('game.ad.patch.browse', 'Browse team ZIPs')}
        </Button>
      )}
      <details open={open} onToggle={event => setOpen(event.currentTarget.open)}>
        <summary ref={summary} className={classes.heading}>
          <Icon path={mdiChartTimelineVariant} size={0.85} aria-hidden />
          <Text component="span" size="sm" fw={600}>{t('game.ad.patch.activity', 'Patch activity across teams')}</Text>
          {error && !open ? (
            <Text component="span" className={classes.delay} size="xs" role="alert">
              {failureMessage}
            </Text>
          ) : data && (
            <span className={classes.delay}>
              <Icon path={mdiClockOutline} size={0.65} aria-hidden />
              {t('game.ad.patch.team_delay', '{{ticks}}-tick delay', { ticks: named?.delayTicks ?? 1 })}
            </span>
          )}
          <Icon className={classes.chevron} path={mdiChevronDown} size={0.8} aria-hidden />
        </summary>
        <Stack gap="xs" p="xs">
          {error ? (
            <StatusAlert tone="error" action={
              <Button size="xs" variant="default" loading={isValidating} onClick={() => {
                summary.current?.focus({ preventScroll: true })
                void mutate()
              }}>
                {t('game.ad.patch.activity_retry', 'Reload patch activity')}
              </Button>
            }>
              {failureMessage}
            </StatusAlert>
          ) : !data && <LoadingState variant="inline" />}
          {data && (!error || !!rows?.length) && (
            <>
              <Group justify="space-between" wrap="nowrap" gap="xs">
                <div className={classes.context}>
                  <Text size="sm" fw={600}>{named?.challenge ?? tableName}</Text>
                  <Text size="xs" c="dimmed">
                    {named
                      ? t('game.ad.patch.team_scope', 'Other teams in your division')
                      : t('game.ad.patch.activity_help', 'Anonymous totals per tick')}
                  </Text>
                </div>
                {!error && (
                  <ActionIcon variant="default" size="lg" loading={isValidating} aria-label={refresh}
                    title={refresh} onClick={() => {
                      if (isValidating) return
                      summary.current?.focus({ preventScroll: true })
                      void mutate()
                    }}>
                    <Icon path={mdiRefresh} size={0.8} aria-hidden />
                  </ActionIcon>
                )}
              </Group>
              {rows?.length ? (
                <Table className={classes.table} aria-label={tableName} layout="fixed" horizontalSpacing="xs" verticalSpacing="xs">
                  <Table.Thead>
                    <Table.Tr>
                      {named && <Table.Th>{t('game.ad.patch.team_name', 'Team')}</Table.Th>}
                      <Table.Th className={classes.tick}>{t('game.ad.patch.activity_tick', 'Tick')}</Table.Th>
                      <Table.Th className={classes.count}>{t('game.ad.patch.activity_deploys', 'ZIP deploys')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {rows.map((row, index) => (
                      <Fragment key={`${row.tick}-${index}`}>
                        <Table.Tr>
                          {named && <Table.Td fw={500}><bdi>{row.teamName}</bdi></Table.Td>}
                          <Table.Td className={classes.tick}>{row.tick}</Table.Td>
                          <Table.Td className={classes.count}><span>{row.deployments}</span></Table.Td>
                        </Table.Tr>
                        {!!row.zips?.length && (
                          <Table.Tr>
                            <Table.Td colSpan={3}>
                              <Group gap="xs">
                                {row.zips.map((id, i, ids) => (
                                  <PublishedZip key={id} {...{ gameId, challengeId, id }} team={row.teamName}
                                    tick={row.tick} number={ids.length > 1 ? i + 1 : undefined} />
                                ))}
                              </Group>
                            </Table.Td>
                          </Table.Tr>
                        )}
                      </Fragment>
                    ))}
                  </Table.Tbody>
                </Table>
              ) : (
                <StatusAlert tone="neutral">
                  {named
                    ? t('game.ad.patch.team_empty', 'No deployments from other teams are visible yet.')
                    : t('game.ad.patch.activity_empty', 'No rounds are available yet.')}
                </StatusAlert>
              )}
            </>
          )}
          {(cursor || named?.next) && (
            <Group gap="xs" justify="space-between">
              {cursor && (
                <Button size="xs" variant="default" onClick={() => setCursor(undefined)}>
                  {t('game.ad.patch.team_latest', 'Latest activity')}
                </Button>
              )}
              {named?.next && !error && (
                <Button size="xs" variant="default" ml="auto" disabled={isValidating} onClick={() => setCursor(named.next ?? undefined)}>
                  {t('game.ad.patch.team_more', 'Next page')}
                </Button>
              )}
            </Group>
          )}
          {data && !error && (
            <Group gap="xs" align="flex-start" wrap="nowrap" c="dimmed">
              <Icon path={mdiLockOutline} size={0.7} aria-hidden />
              <Text size="xs" flex={1}>
                {sharing
                  ? t('game.ad.patch.shared_notice', 'Successful deployments are shared automatically after the event delay. Review downloaded files before running them.')
                  : t('game.ad.patch.archive_notice', 'ZIP contents stay private. Marked file changes may appear after the event and practice end.')}
              </Text>
            </Group>
          )}
        </Stack>
      </details>
    </div>
  )
}

type Activity = Awaited<ReturnType<typeof api.game.getTeamPatchActivity>>
export type DirectoryProps = Omit<Props, 'currentRound' | 'onSharingDelay'> & {
  challenge: string
  complete?: Exclude<Activity, unknown[] | null>
  needsRefresh: boolean
  onUnavailable: (refreshCounts: boolean) => void
}
export const ZipDirectoryContext = createContext<{
  trigger: RefObject<HTMLButtonElement | null>
  open: (directory: DirectoryProps) => void
  withdraw: (serviceId: number) => void
} | null>(null)

export function ZipDirectory({ close, ...props }: DirectoryProps & { close: () => void }) {
  const { t } = useTranslation()
  const [opened, setOpened] = useState(true)
  const [remote, setRemote] = useState(!props.complete || props.needsRefresh)
  const [query, setQuery] = useState('')
  const normalized = patchSearch(query, t('game.ad.patch.activity_tick', 'Tick'), t('game.content.ad.round', 'Round'))
  const [debounced] = useDebouncedValue(normalized, 300)
  const search = remote ? debounced : normalized
  const input = useRef<HTMLInputElement>(null)
  const label = t('game.ad.patch.browse', 'Browse team ZIPs')
  return (
    <AccessibleModal opened={opened} onClose={() => setOpened(false)} onExitTransitionEnd={close}
      returnFocus={false} size="lg" title={label} zIndex="var(--app-z-feedback)">
        <Stack gap="sm">
          <Text size="sm" fw={600} className={classes.team}>{props.challenge}</Text>
          <SearchInput visibleLabel data-autofocus inputRef={input} maxLength={100}
            label={t('game.ad.patch.search', 'Search by team or tick')}
            placeholder={t('game.ad.patch.search_hint', 'Team, tick or round')}
            value={query} onChange={setQuery} />
          {search === normalized ?
            <ZipResults key={search} {...props} remote={remote} refresh={() => setRemote(true)} search={search} clear={() => {
              setQuery('')
              input.current?.focus()
            }} /> : <LoadingState variant="inline" />}
        </Stack>
    </AccessibleModal>
  )
}

type ResultsProps = DirectoryProps & { search: string; clear: () => void; remote: boolean; refresh: () => void }

function ZipResults(props: ResultsProps) {
  const [pages, setPages] = useState<ActivityCursor[]>([])
  return <ZipPage key={pages.length} {...props} pages={pages} setPages={setPages} />
}

function ZipPage({ gameId, challengeId, serviceId, search, clear, pages, setPages, complete, remote, onUnavailable, refresh: requestRefresh }: ResultsProps & {
  pages: ActivityCursor[]; setPages: (pages: ActivityCursor[]) => void
}) {
  const { t } = useTranslation()
  const cursor = pages.at(-1)
  const request = useCallback((signal: AbortSignal) =>
    api.game.getTeamPatchActivity(gameId, challengeId, cursor, { signal }, search),
  [gameId, challengeId, cursor, search])
  const { data, isValidating, error, mutate } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/patch-activity/zips/${serviceId}/${cursor?.afterTick ?? 0}/${cursor?.afterTeam ?? 0}?q=${encodeURIComponent(search)}`,
    active: remote, request, refreshInterval: 0, revalidateOnFocus: false, revalidateOnReconnect: false,
    slowRecoveryMs: 15_000,
    recoverInterruptedRead: true,
  })
  const named = data && !Array.isArray(data) ? data : !cursor ? complete : undefined
  const rows = named?.items.filter(row => row.zips?.length && (named !== complete ||
    row.teamName.toLowerCase().includes(search.toLowerCase()) || String(row.tick) === search)) ?? []
  const next = named?.next
  const count = rows.reduce((n, row) => n + (row.zips?.length ?? 0), 0)
  const refresh = t('game.ad.patch.activity_refresh', 'Refresh activity')
  const denied = [401, 403, 404].includes(httpErrorStatus(error) ?? 0)
  const withdrawn = data === null || Array.isArray(data) || named?.shareDeployedZips === false
  useEffect(() => {
    if (denied || withdrawn) onUnavailable(!denied && data !== null)
  }, [denied, withdrawn, onUnavailable, data])
  if (denied || withdrawn) return null
  return (
    <>
      <Group justify="space-between" gap="xs">
        <Text size="xs" c="dimmed" role="status">
          {named && t('game.ad.patch.zip_count', 'Page {{page}} · {{total}} ZIPs on this page', { page: pages.length + 1, total: count })}
        </Text>
        <ActionIcon variant="default" size="lg" aria-label={refresh} title={refresh}
          aria-disabled={isValidating} aria-busy={isValidating} onClick={() => {
            if (!remote) requestRefresh()
            else if (!isValidating) void mutate()
          }}>
          <Icon path={mdiRefresh} size={0.8} aria-hidden />
        </ActionIcon>
      </Group>
      {error && !isAbortError(error) && <StatusAlert tone="warning">
        {isChallengePollRetryable(error)
          ? t('game.ad.patch.activity_recovering', 'Patch activity could not refresh. Retrying automatically.')
          : t('game.ad.patch.activity_failed', 'Could not load patch activity.')}
      </StatusAlert>}
      {!named ? (!error || isAbortError(error)) && <LoadingState variant="inline" /> : rows.length ? (
        <Stack gap="xs" className={classes.files} role="region" tabIndex={0}
          aria-label={t('game.ad.patch.activity_table', 'Successful ZIP deployments')}>
          {rows.map(({ teamName, tick, zips }) => (
            <Group key={zips?.[0]} className={classes.file} gap="xs" justify="space-between">
              <div className={classes.team}>
                <Text size="sm" fw={600}><bdi>{teamName}</bdi></Text>
                <Text size="xs" c="dimmed">{t('game.ad.patch.activity_tick', 'Tick')} {tick}</Text>
              </div>
              <Group gap="xs">
                {zips?.map((id, i) => (
                  <PublishedZip key={id} {...{ gameId, challengeId, id, tick }} team={teamName}
                    number={zips.length > 1 ? i + 1 : undefined} />
                ))}
              </Group>
            </Group>
          ))}
        </Stack>
      ) : (
        <StatusAlert tone="neutral" action={search && <Button size="xs" variant="default" onClick={clear}>
          {t('common.workspace.clear_search', 'Clear search')}
        </Button>}>
          {search ? t('game.ad.patch.no_match', 'No shared ZIPs match your search.') :
            t('game.ad.patch.no_files', 'No ZIPs are available after the sharing delay yet.')}
        </StatusAlert>
      )}
      {(cursor || next) && (
        <Group justify="space-between" gap="xs">
          <Button size="xs" variant="default" disabled={!cursor} onClick={() => setPages(pages.slice(0, -1))}>
            {t('game.ad.patch.previous', 'Previous page')}
          </Button>
          <Button size="xs" variant="default" disabled={!next || isValidating || !!error}
            onClick={() => next && setPages([...pages, next])}>
            {t('game.ad.patch.team_more', 'Next page')}
          </Button>
        </Group>
      )}
    </>
  )
}
