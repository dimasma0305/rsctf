import { Button, Center, Divider, Group, ScrollArea, Stack, Text, Title } from '@mantine/core'
import { useElementSize, useLocalStorage, useSessionStorage } from '@mantine/hooks'
import { mdiCrown, mdiFlagOutline, mdiSwordCross, mdiVpn } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useCallback, useEffect, useState, useMemo, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useParams } from 'react-router'
import type { AdStateOwner } from '@Components/AdChallengePanel'
import { AiChatPendingNotice, useAiChatPendingChallenges } from '@Components/AiChatPendingNotice'
import { ChallengeCard } from '@Components/ChallengeCard'
import { Empty } from '@Components/Empty'
import { GameChallengeModal } from '@Components/GameChallengeModal'
import { VpnAvailability } from '@Components/VpnAvailability'
import { WriteupSubmitModal } from '@Components/WriteupSubmitModal'
import { ChallengeGlobe, type GlobeNode } from '@Components/competition/ChallengeGlobe'
import { ChallengeList } from '@Components/competition/ChallengeList'
import { ChallengePanelSkeleton } from '@Components/competition/ChallengePanelSkeleton'
import { ChallengeToolbar } from '@Components/competition/ChallengeToolbar'
import { useChallengeWorkspace } from '@Components/competition/ChallengeWorkspace'
import {
  isAcceptedSolve,
  matchesChallengeSearch,
  resolveChallengeView,
  sortChallenges,
  type ChallengeView,
} from '@Components/competition/model'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { closeEventChallengeHash, eventChallengeHash } from '@Utils/ChallengeLinks'
import { downloadEventVpnConfig } from '@Utils/EventVpnDownload'
import { allowEventVpnReconnectRetry, isEventVpnAccessError } from '@Utils/EventVpnProof'
import { showErrorMsg, SubmissionTypeIconMap, useChallengeCategoryLabelMap } from '@Utils/Shared'
import { useIsMobile } from '@Utils/ThemeOverride'
import { useGameStatus, useGameTeamInfo } from '@Hooks/useGame'
import { useUrlTab } from '@Hooks/useUrlTab'
import { ChallengeInfo, ChallengeCategory, ChallengeType, SubmissionType } from '@Api'
import classes from '@Styles/ChallengePanel.module.css'

type ChallengePanelProps = {
  openerRef: React.RefObject<HTMLElement | null>
  teamState: ReturnType<typeof useGameTeamInfo>
  adStateOwner?: AdStateOwner
  activity?: ReactNode
}

export const ChallengePanel: FC<ChallengePanelProps> = ({ teamState, adStateOwner, activity, openerRef }) => {
  const { pathname, search: locationSearch, hash } = useLocation()
  const challengeHref = (chal: ChallengeInfo) =>
    pathname + locationSearch + eventChallengeHash(chal.id, chal.title, hash)
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')

  const { teamInfo, game, error: teamInfoError, mutate: mutateTeamInfo } = teamState
  const challenges = teamInfo?.challenges
  const { finished } = useGameStatus(game)
  const isCompact = useIsMobile()
  const { ref: workspaceRef, width: workspaceWidth } = useElementSize()
  // Keep the results column usable beside the detail panel, even with the rail expanded.
  const inlineDetail = workspaceWidth >= 1200
  const [sort, setSort] = useUrlTab('sort', ['name', 'score', 'solves'], 'name')
  const [viewPreference, setViewPreference] = useLocalStorage<ChallengeView | null>({
    key: 'challenge-explorer-view',
    defaultValue: null,
    getInitialValueInEffect: false,
  })
  // Retain the initial preference for Back navigation to the URL without a view.
  const defaultView = useRef(resolveChallengeView(viewPreference, isCompact ? 'list' : 'cards')).current
  const [view, setUrlView] = useUrlTab('view', ['cards', 'list', 'globe'], defaultView)
  const setView = (next: ChallengeView) => {
    setUrlView(next)
    setViewPreference(next)
  }
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()

  const categories = useMemo(() => Object.keys(challenges ?? {}).sort(), [challenges])
  const [selectedCategory, setActiveTab] = useUrlTab('category', ['All', ...Object.values(ChallengeCategory)], 'All')
  const activeTab = selectedCategory === 'All' || categories.includes(selectedCategory) ? selectedCategory : 'All'
  const workspace = useChallengeWorkspace()
  const searchRef = useRef<HTMLInputElement>(null)
  const [search, setSearch] = useState(() => workspace?.search ?? '')
  useEffect(() => {
    if (workspace) workspace.search = search
  }, [workspace, search])

  const [hideSolved, setHideSolved] = useSessionStorage<boolean>({
    key: `challenge-hide-solved:${numId}`,
    sync: false,
    defaultValue: false,
    getInitialValueInEffect: false,
  })

  // 4-way filter: All / CTF (jeopardy) / A&D / KotH — distinct buckets so a
  // mixed game can drill into one engine at a time. Visible only when the
  // game actually has more than one kind to switch between.
  const [challengeKind, setChallengeKind] = useSessionStorage<'all' | 'jeopardy' | 'ad' | 'koth'>({
    key: `challenge-kind:${numId}`,
    sync: false,
    defaultValue: 'all',
    getInitialValueInEffect: false,
  })

  const resetFilters = () => {
    setSearch('')
    setHideSolved(false)
    setActiveTab('All')
    setChallengeKind('all')
  }
  const resetList = () => {
    resetFilters()
    searchRef.current?.focus()
  }

  const kindOf = (c: ChallengeInfo): 'jeopardy' | 'ad' | 'koth' =>
    c.type === ChallengeType.AttackDefense ? 'ad' : c.type === ChallengeType.KingOfTheHill ? 'koth' : 'jeopardy'

  const matchesKind = (c: ChallengeInfo) => challengeKind === 'all' || kindOf(c) === challengeKind

  const allChallenges = useMemo(() => {
    const all = Object.values(challenges ?? {}).flat()
    // Stable sort by ID first
    return all.sort((a, b) => a.id - b.id)
  }, [challenges])

  const solvedIds = useMemo(
    () => new Set((teamInfo?.rank?.solvedChallenges ?? []).filter(isAcceptedSolve).map((item) => item.id)),
    [teamInfo?.rank?.solvedChallenges]
  )

  // Switcher visibility — show only when there's more than one bucket to choose between.
  const { hasJeopardy, hasAd, hasKoth, kindsPresent } = useMemo(() => {
    let j = false,
      a = false,
      k = false
    for (const c of allChallenges) {
      const kind = kindOf(c)
      if (kind === 'jeopardy') j = true
      else if (kind === 'ad') a = true
      else k = true
      if (j && a && k) break
    }
    return { hasJeopardy: j, hasAd: a, hasKoth: k, kindsPresent: [j, a, k].filter(Boolean).length }
  }, [allChallenges])

  // Coerce out-of-band state if the game doesn't actually have the selected kind
  // (e.g. operator disabled all KotH challenges while the user had it selected).
  useEffect(() => {
    if (!challenges) return
    if (challengeKind === 'jeopardy' && !hasJeopardy) setChallengeKind('all')
    if (challengeKind === 'ad' && !hasAd) setChallengeKind('all')
    if (challengeKind === 'koth' && !hasKoth) setChallengeKind('all')
  }, [challenges, challengeKind, hasJeopardy, hasAd, hasKoth, setChallengeKind])

  const currentChallenges = useMemo(() => {
    const candidates = activeTab === 'All' ? allChallenges : (challenges?.[activeTab] ?? [])
    return sortChallenges(
      candidates.filter(
        (chal) =>
          matchesKind(chal) &&
          matchesChallengeSearch(chal, search, challengeCategoryLabelMap.get(chal.category)?.name) &&
          (!hideSolved || !solvedIds.has(chal.id))
      ),
      sort
    )
  }, [
    challenges,
    activeTab,
    allChallenges,
    hideSolved,
    solvedIds,
    challengeKind,
    search,
    sort,
    challengeCategoryLabelMap,
  ])

  // When the user is viewing "All" on a mixed game, split the rendered list
  // into kind-segregated sections (Jeopardy / A&D / KotH) with a visual
  // header + divider between them — otherwise a hill tile sandwiched between
  // jeopardy tiles is easy to miss. Single-kind games skip the headers
  // (no value in a "KotH" header when everything is KotH anyway).
  const groupedSections = useMemo(() => {
    const filtered = currentChallenges
    const groupingEnabled = challengeKind === 'all' && kindsPresent >= 2
    if (!groupingEnabled) {
      return [{ kind: null as 'jeopardy' | 'ad' | 'koth' | null, items: filtered }]
    }
    const j: ChallengeInfo[] = []
    const a: ChallengeInfo[] = []
    const k: ChallengeInfo[] = []
    for (const c of filtered) {
      const kind = kindOf(c)
      if (kind === 'jeopardy') j.push(c)
      else if (kind === 'ad') a.push(c)
      else k.push(c)
    }
    return [
      { kind: 'jeopardy' as const, items: j },
      { kind: 'ad' as const, items: a },
      { kind: 'koth' as const, items: k },
    ].filter((s) => s.items.length > 0)
  }, [currentChallenges, challengeKind, kindsPresent])
  const singleCardGroups = groupedSections.length > 1 && groupedSections.every((section) => section.items.length === 1)

  const [selection, setSelection] = useState<{ gameId: number; challengeId: number } | null>(null)
  const [detailOpened, setDetailOpened] = useState(false)
  const openChallenge = useCallback(
    (chal: ChallengeInfo) => {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
      setSelection({ gameId: numId, challengeId: chal.id })
      setDetailOpened(true)
      window.location.hash = eventChallengeHash(chal.id, chal.title, hash)
    },
    [numId, hash, openerRef]
  )
  // Not polled: one read per page, refreshed by solves and disclosure saves.
  const aiChatPending = useAiChatPendingChallenges(numId, game?.aiChatLinksRequired === true, allChallenges)
  const aiChatPendingIds = useMemo(() => new Set(aiChatPending.map((item) => item.id)), [aiChatPending])
  const { iconMap, colorMap } = SubmissionTypeIconMap(0.8)
  const [writeupSubmitOpened, setWriteupSubmitOpened] = useState(false)
  const { t } = useTranslation()
  const [eventVpnDownloading, setEventVpnDownloading] = useState(false)
  const eventVpnDisconnected = Boolean(
    game?.vpnAccessRequired && isEventVpnAccessError(teamInfoError) && teamInfoError.kind === 'disconnected'
  )

  const onDownloadEventVpn = async () => {
    if (eventVpnDownloading) return
    setEventVpnDownloading(true)
    try {
      await downloadEventVpnConfig(numId)
    } catch (error) {
      showErrorMsg(error, t)
    } finally {
      setEventVpnDownloading(false)
    }
  }

  const retryTeamInfo = () => {
    if (eventVpnDisconnected) allowEventVpnReconnectRetry(numId)
    void mutateTeamInfo()
  }

  const ownedHashChallengeId = useMemo(
    () =>
      ownedChallengeIdFromHash(
        hash,
        allChallenges.map((item) => item.id)
      ),
    [allChallenges, hash]
  )
  const challenge =
    selection?.gameId === numId && selection.challengeId === ownedHashChallengeId
      ? (allChallenges.find((item) => item.id === selection.challengeId) ?? null)
      : null

  const globeNodes = useMemo((): GlobeNode[] => {
    if (activeTab === 'All' && !search.trim() && currentChallenges.length > 8 && categories.length > 1) {
      return categories.flatMap((category) => {
        const count = currentChallenges.filter((item) => item.category === category).length
        return count
          ? [
              {
                id: `category-${category}`,
                label: challengeCategoryLabelMap.get(category as ChallengeCategory)?.name ?? category,
                count,
                onSelect: () => setActiveTab(category as ChallengeCategory),
              },
            ]
          : []
      })
    }
    return currentChallenges.map((item) => ({
      id: String(item.id),
      label: item.title,
      solved: solvedIds.has(item.id),
      selected: item.id === challenge?.id,
      onSelect: () => openChallenge(item),
    }))
  }, [
    activeTab,
    search,
    currentChallenges,
    categories,
    challengeCategoryLabelMap,
    solvedIds,
    challenge?.id,
    openChallenge,
  ])

  useEffect(() => {
    setSelection(null)
    setDetailOpened(false)
    setWriteupSubmitOpened(false)
  }, [numId])

  const previousDetail = useRef<number | null>(null)
  const lastClosed = useRef<{ gameId: number; challengeId: number; opener: HTMLElement } | null>(null)
  useEffect(() => {
    const challengeId = ownedHashChallengeId
    const previousId = previousDetail.current
    previousDetail.current = challengeId
    if (challengeId === null) {
      setSelection(null)
      setDetailOpened(false)
      if (previousId !== null) {
        const opener = openerRef.current
        openerRef.current = null
        lastClosed.current = opener ? { gameId: numId, challengeId: previousId, opener } : null
        const frame = requestAnimationFrame(() => {
          if (opener?.isConnected && opener.getClientRects().length) opener.focus()
          else searchRef.current?.focus()
        })
        return () => cancelAnimationFrame(frame)
      }
      return
    }

    // A hash is only a request to open a challenge. It becomes authoritative
    // after this game's current team response proves ownership.
    const closed = lastClosed.current
    lastClosed.current = null
    if (
      document.activeElement instanceof HTMLElement &&
      document.activeElement.closest('[data-guide="challenge-card"]')
    ) {
      openerRef.current = document.activeElement
    } else if (
      !openerRef.current &&
      closed?.gameId === numId &&
      closed.challengeId === challengeId &&
      closed.opener === document.activeElement
    ) {
      // Forward can reopen the same challenge without another Toolkit click.
      openerRef.current = closed.opener
    } else if (previousId !== null && openerRef.current !== document.activeElement) {
      // Back/Forward can select a different challenge without a click.
      openerRef.current = null
    }
    setSelection({ gameId: numId, challengeId })
    setDetailOpened(true)
  }, [numId, ownedHashChallengeId, openerRef])

  if (teamInfoError && !teamInfo) {
    return (
      <Center h={isCompact ? undefined : 'calc(100vh - 100px)'} w="100%" p="md">
        <StatusAlert
          tone={eventVpnDisconnected ? 'info' : 'error'}
          iconPath={eventVpnDisconnected ? mdiVpn : undefined}
          title={
            eventVpnDisconnected
              ? t('game.vpn.challenge_list_title', 'Connect to the event VPN to load challenges')
              : t('game.content.challenge_load_failed.title', 'Challenges could not be loaded')
          }
          role="alert"
          maw="32rem"
        >
          <Stack gap="sm">
            {eventVpnDisconnected ? (
              <VpnAvailability>
                <Text size="sm">
                  {t(
                    'game.vpn.challenge_list_description',
                    'This event protects its challenge APIs with WireGuard. Download and import your personal profile, connect it, then retry.'
                  )}
                </Text>
                <Button
                  fullWidth
                  onClick={() => void onDownloadEventVpn()}
                  loading={eventVpnDownloading}
                  data-guide="event-vpn-download"
                >
                  {t('game.button.event_vpn', 'Download event VPN')}
                </Button>
              </VpnAvailability>
            ) : (
              <Text size="sm">
                {t(
                  'game.content.challenge_load_failed.description',
                  'You may not have access to this event, or the request failed. Try again after checking your membership.'
                )}
              </Text>
            )}
            <Stack gap="xs">
              <Button fullWidth variant="default" onClick={retryTeamInfo}>
                {eventVpnDisconnected
                  ? t('challenge.vpn.retry', 'I’m connected — retry')
                  : t('common.button.retry', 'Retry')}
              </Button>
            </Stack>
          </Stack>
        </StatusAlert>
      </Center>
    )
  }

  if (!challenges) return <ChallengePanelSkeleton view={view} />

  if (allChallenges.length === 0) {
    return (
      <Center h="calc(100vh - 100px)" w="100%">
        <Empty
          bordered
          description={t('game.content.no_challenge')}
          fontSize="xl"
          mdiPath={mdiFlagOutline}
          iconSize={2.6}
        />
      </Center>
    )
  }

  return (
    <div ref={workspaceRef} className={classes.explorer}>
      <ChallengeToolbar
        compact={isCompact}
        detailOverlayOpen={Boolean(detailOpened && challenge?.id && !inlineDetail)}
        searchRef={searchRef}
        search={search}
        onSearch={setSearch}
        view={view}
        onView={setView}
        sort={sort}
        onSort={setSort}
        category={activeTab}
        onCategory={setActiveTab}
        categories={categories.map((category) => ({
          value: category as ChallengeCategory,
          count: challenges[category].length,
        }))}
        kind={challengeKind}
        onKind={setChallengeKind}
        kinds={[
          ...(hasJeopardy ? ['jeopardy' as const] : []),
          ...(hasAd ? ['ad' as const] : []),
          ...(hasKoth ? ['koth' as const] : []),
        ]}
        hideSolved={hideSolved}
        onHideSolved={setHideSolved}
        shown={currentChallenges.length}
        total={allChallenges.length}
        onReset={resetFilters}
        onResetList={resetList}
        onWriteup={game?.writeupRequired ? () => setWriteupSubmitOpened(true) : undefined}
      />
      <div
        className={classes.workspace}
        data-competition-workspace
        data-detail-open={(detailOpened && inlineDetail) || undefined}
        data-live-detail={(challenge && kindOf(challenge) !== 'jeopardy') || undefined}
      >
        <div className={classes.panel}>
          <AiChatPendingNotice challenges={aiChatPending} onOpen={openChallenge} />
          <ScrollArea
            pos="relative"
            offsetScrollbars
            scrollbarSize={4}
            classNames={{ root: classes.scrollArea }}
            viewportProps={{
              tabIndex: 0,
              role: 'region',
              'aria-label': t('game.label.challenge_results', 'Challenge list'),
            }}
          >
            {/* if rank is 0, and have no division, means scoreboard not ready yet */}
            {!teamInfo.rank?.divisionId && !teamInfo?.rank?.rank ? (
              <Center h="calc(100vh - 10rem)">
                <Stack gap={0}>
                  <Title order={2}>{t('game.content.scoreboard_not_ready.title')}</Title>
                  <Text>{t('game.content.scoreboard_not_ready.comment')}</Text>
                </Stack>
              </Center>
            ) : currentChallenges.length && view === 'globe' ? (
              <ChallengeGlobe
                nodes={globeNodes}
                scope={`${numId}:${activeTab}:${challengeKind}:${search}:${hideSolved}`}
              />
            ) : currentChallenges.length && view === 'list' ? (
              <ChallengeList
                challenges={currentChallenges}
                solvedIds={solvedIds}
                progressById={
                  new Map(
                    (teamInfo?.rank?.solvedChallenges ?? []).flatMap((item) =>
                      item.flagProgress ? [[item.id, item.flagProgress] as const] : []
                    )
                  )
                }
                disclosurePendingIds={aiChatPendingIds}
                selectedId={challenge?.id}
                challengeHref={challengeHref}
                sort={sort}
              />
            ) : currentChallenges && currentChallenges.length ? (
              <Stack gap="sm" p="xs" pt={0} className={singleCardGroups ? classes.singletons : undefined}>
                {groupedSections.map((section, idx) => {
                  const sectionHeader = section.kind ? (
                    <Group gap="xs" align="center" wrap="nowrap" mt={idx === 0 || singleCardGroups ? 0 : 'sm'}>
                      <Icon
                        path={
                          section.kind === 'jeopardy'
                            ? mdiFlagOutline
                            : section.kind === 'ad'
                              ? mdiSwordCross
                              : mdiCrown
                        }
                        size={0.8}
                        color={
                          section.kind === 'jeopardy'
                            ? 'var(--mantine-color-blue-6)'
                            : section.kind === 'ad'
                              ? 'var(--mantine-color-red-6)'
                              : 'var(--mantine-color-violet-6)'
                        }
                      />
                      <Title order={2} size="h4">
                        {section.kind === 'jeopardy'
                          ? t('game.content.section.jeopardy', 'Jeopardy challenges')
                          : section.kind === 'ad'
                            ? t('game.content.section.ad', 'Attack & Defense')
                            : t('game.content.section.koth', 'King of the Hill')}
                      </Title>
                      <Text size="xs" c="dimmed">
                        ({section.items.length})
                      </Text>
                      <Divider
                        flex={1}
                        ml="xs"
                        color={section.kind === 'jeopardy' ? 'blue' : section.kind === 'ad' ? 'red' : 'violet'}
                        opacity={0.4}
                      />
                    </Group>
                  ) : null
                  return (
                    <Stack key={section.kind ?? 'all'} gap="xs">
                      {sectionHeader}
                      <div className={classes.challengeGrid} data-motion="page">
                        {section.items.map((chal) => {
                          const status = teamInfo?.rank?.solvedChallenges?.find((c) => c.id === chal.id)?.type
                          const solved =
                            status !== SubmissionType.Unaccepted &&
                            status !== SubmissionType.Partial &&
                            status !== undefined

                          return (
                            <ChallengeCard
                              key={chal.id}
                              adStateOwner={adStateOwner}
                              challenge={chal}
                              iconMap={iconMap}
                              colorMap={colorMap}
                              href={challengeHref(chal)}
                              selected={detailOpened && challenge?.id === chal.id}
                              solved={solved}
                              flagProgress={
                                teamInfo?.rank?.solvedChallenges?.find((c) => c.id === chal.id)?.flagProgress
                              }
                              disclosurePending={aiChatPendingIds.has(chal.id)}
                              teamId={teamInfo?.rank?.id}
                            />
                          )
                        })}
                      </div>
                    </Stack>
                  )
                })}
              </Stack>
            ) : (
              <Center mih={240} p="lg">
                <Stack gap="xs" align="center">
                  <Title order={2} size="h3">
                    {t('common.workspace.no_challenges', 'No matching challenges')}
                  </Title>
                  <Text size="sm" c="dimmed" ta="center">
                    {t('common.workspace.challenge_filter_hint', 'Try another search or clear your filters.')}
                  </Text>
                  <Button variant="default" onClick={resetList}>
                    {t('common.workspace.reset_filters', 'Reset filters')}
                  </Button>
                </Stack>
              </Center>
            )}
          </ScrollArea>
          {activity}
        </div>
        {game?.writeupRequired && (
          <WriteupSubmitModal
            opened={writeupSubmitOpened}
            onClose={() => setWriteupSubmitOpened(false)}
            withCloseButton
            size="min(32rem, calc(100vw - 1.5rem))"
            gameId={numId}
            writeupDeadline={teamInfo.writeupDeadline}
          />
        )}
        {detailOpened && challenge?.id && (
          <GameChallengeModal
            embedded={inlineDetail}
            onRevealInList={currentChallenges.some((item) => item.id === challenge.id) ? undefined : resetFilters}
            drawer={!inlineDetail && !isCompact}
            gameId={numId}
            gameTitle={game?.title ?? ''}
            opened={detailOpened}
            challengeOwned={selection?.gameId === numId && selection.challengeId === challenge.id}
            withCloseButton
            onClose={() => {
              window.location.hash = closeEventChallengeHash(hash)
              setDetailOpened(false)
              setSelection(null)
            }}
            gameEnded={finished}
            practiceMode={game?.practiceMode}
            eventVpnRequired={game?.vpnAccessRequired}
            aiChatLinksEnabled={game?.aiChatLinksEnabled === true}
            solverUploadsEnabled={game?.solverUploadsEnabled === true}
            status={teamInfo?.rank?.solvedChallenges?.find((c) => c.id === challenge?.id)?.type}
            cateData={challengeCategoryLabelMap.get(
              (challenge?.category as ChallengeCategory) ?? ChallengeCategory.Misc
            )!}
            title={challenge?.title ?? ''}
            score={challenge?.score ?? 0}
            challengeId={challenge.id}
            adStateOwner={adStateOwner}
          />
        )}
      </div>
    </div>
  )
}

export const challengeIdFromHash = (hash: string): number | null => {
  const match = /^#([1-9]\d*)(?:-|&|$)/.exec(hash)
  if (!match) return null
  const id = Number(match[1])
  return Number.isSafeInteger(id) ? id : null
}

export const ownedChallengeIdFromHash = (hash: string, currentChallengeIds: readonly number[]): number | null => {
  const id = challengeIdFromHash(hash)
  return id !== null && currentChallengeIds.includes(id) ? id : null
}
