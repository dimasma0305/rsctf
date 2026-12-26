import { Center, SegmentedControl, Stack } from '@mantine/core'
import { useLocalStorage } from '@mantine/hooks'
import { mdiCrown, mdiFlagOutline, mdiScaleBalance, mdiSnowflake, mdiSwordCross } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useCallback, useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigate, useParams } from 'react-router'
import { AdScoreboardTable } from '@Components/AdScoreboardTable'
import { CombinedScoreboardTable } from '@Components/CombinedScoreboardTable'
import { FirstBloodStandings } from '@Components/FirstBloodStandings'
import { GameStatus } from '@Components/GameCard'
import { KothScoreboardTable } from '@Components/KothScoreboardTable'
import { ScoreboardTable } from '@Components/ScoreboardTable'
import { TeamRank } from '@Components/TeamRank'
import { WithGameTab } from '@Components/WithGameTab'
import { GAME_PAGE_CONTENT_WIDTH, WithNavBar } from '@Components/WithNavbar'
import { ScoreTimeLine } from '@Components/charts/ScoreTimeLine'
import { MobileScoreboardTable } from '@Components/mobile/ScoreboardTable'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { useIsMobile } from '@Utils/ThemeOverride'
import {
  useAdScoreboard,
  useCombinedScoreboard,
  useGame,
  useGameScoreboardPoll,
  useGameTeamInfo,
  useGameStatus,
  useKothScoreboard,
} from '@Hooks/useGame'
import { useScoreboardLiveRefresh } from '@Hooks/useScoreboardLiveRefresh'
import { useScoreboardPage } from '@Hooks/useScoreboardPage'
import classes from '@Styles/GameScoreboard.module.css'

type ScoreboardTab = 'overall' | 'jeopardy' | 'ad' | 'koth'
const ALL_TABS: ScoreboardTab[] = ['overall', 'jeopardy', 'ad', 'koth']
// Per-game last-tab memory key. Keyed on gameId so switching between games
// doesn't carry the wrong tab over.
const tabStorageKey = (gameId: number) => `scoreboard-tab-${gameId}`

const Scoreboard: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  // These two general-game reads are needed once for tab discovery. The visible
  // A&D/KotH board owns live polling, so do not keep unrelated endpoints hot.
  const teamState = useGameTeamInfo(numId, false)
  const { teamInfo, error: teamInfoError } = teamState
  const { t } = useTranslation()
  const navigate = useNavigate()
  const location = useLocation()
  // Keep the public catalog loaded even on direct #ad/#koth links. Anonymous
  // visitors cannot rely on the user-gated /Details response for tab discovery.
  const isMobile = useIsMobile(1080)
  const scoreboardQuery = useScoreboardPage(numId, isMobile)
  const { divisionId, setDivisionId } = scoreboardQuery
  const { scoreboard, error: scoreboardError, mutate: mutateJeopardyScoreboard } = scoreboardQuery
  const { game } = useGame(numId)
  const { finished, status } = useGameStatus(game)

  // Derive presence of each engine to pick the board(s) to show. The three boards
  // are independent: jeopardy uses ScoreboardTable, A&D uses the official epoch
  // AdScoreboardTable, and KotH uses its dedicated /Ad/Koth/Scoreboard board.
  //
  // Detect from the PUBLIC scoreboard's challenge list so anonymous (logged-out)
  // visitors get the correct board — the richer teamInfo (/Details) is
  // [RequireUser]-gated and 401s for the public. Prefer the public catalog because
  // Overall weights are game-wide and must not change with one division's VIEW
  // permissions; teamInfo is only a startup fallback.
  const { hasJeopardyChallenges, hasAdChallenges, hasKothChallenges } = useMemo(() => {
    const fromTeam = Object.values(teamInfo?.challenges ?? {}).flat()
    const fromBoard = Object.values(scoreboard?.challenges ?? {}).flat()
    const all = fromBoard.length > 0 ? fromBoard : fromTeam
    return {
      hasJeopardyChallenges: all.some((c) => c.type !== 'AttackDefense' && c.type !== 'KingOfTheHill'),
      hasAdChallenges: all.some((c) => c.type === 'AttackDefense'),
      hasKothChallenges: all.some((c) => c.type === 'KingOfTheHill'),
    }
  }, [teamInfo, scoreboard])
  const tabsResolved = teamInfo != null || scoreboard != null

  const presentTabs = (hasJeopardyChallenges ? 1 : 0) + (hasAdChallenges ? 1 : 0) + (hasKothChallenges ? 1 : 0)
  const showTabs = presentTabs >= 2
  const [showCredits, setShowCredits] = useState(false)
  // Mixed-format games open on the normalized Overall board. A single-format
  // game keeps the existing direct board without an unnecessary selector.
  const defaultTab: ScoreboardTab = showTabs
    ? 'overall'
    : hasJeopardyChallenges
      ? 'jeopardy'
      : hasAdChallenges
        ? 'ad'
        : 'koth'

  // Hash → tab parser (used on mount AND when the hash changes externally,
  // e.g. user pastes a new URL or clicks a #-link). Aliases accepted so a
  // friendly share-link form like #king-of-the-hill works too.
  const parseHash = (h: string): ScoreboardTab | null => {
    const raw = h.replace(/^#/, '').toLowerCase()
    if (raw === 'overall' || raw === 'combined') return 'overall'
    if (raw === 'koth' || raw === 'king-of-the-hill' || raw === 'kingofthehill') return 'koth'
    if (raw === 'ad' || raw === 'attack-defense' || raw === 'attackdefense') return 'ad'
    if (raw === 'jeopardy' || raw === 'ctf') return 'jeopardy'
    return null
  }

  // Persisted active tab — per-game key so each game remembers independently.
  // A valid URL hash takes precedence so pasted/shared links are deterministic.
  const [storedTab, setStoredTab] = useLocalStorage<ScoreboardTab | null>({
    key: tabStorageKey(numId),
    // Keep an unseen game unset until challenge discovery resolves. Capturing
    // the pre-fetch fallback here would make a fresh mixed game remember KotH
    // before we know that its higher-priority A&D/Jeopardy boards exist.
    defaultValue: null,
    getInitialValueInEffect: false,
  })

  // Coerce to a tab that's actually present (e.g. localStorage said 'koth'
  // but the operator disabled all KotH challenges since last visit).
  const requestedTab = parseHash(location.hash)
  const preferredTab = requestedTab ?? storedTab ?? defaultTab
  const effectiveTab: ScoreboardTab =
    (preferredTab === 'overall' && !showTabs) ||
    (preferredTab === 'jeopardy' && !hasJeopardyChallenges) ||
    (preferredTab === 'ad' && !hasAdChallenges) ||
    (preferredTab === 'koth' && !hasKothChallenges)
      ? defaultTab
      : preferredTab
  const standardBoardActive = scoreboard === undefined || (hasJeopardyChallenges && effectiveTab === 'jeopardy')
  useGameScoreboardPoll(numId, status, standardBoardActive, scoreboardQuery)

  // Single click handler: update BOTH storage and URL in one go. No useEffect
  // round-trip; clicking 'A&D' immediately renders A&D and writes #ad.
  const setActiveTab = (v: string | null) => {
    if (!v || !ALL_TABS.includes(v as ScoreboardTab)) return
    const next = v as ScoreboardTab
    setStoredTab(next)
    if (parseHash(location.hash) !== next) {
      // replace: true so the back button doesn't accumulate a step per click.
      navigate(`${location.pathname}${location.search}#${next}`, { replace: true })
    }
  }

  // Persist external hash choices and canonicalize missing/unavailable hashes.
  // Deriving the visible tab from the hash above avoids a mount-time race where
  // the old localStorage value could overwrite a direct #ad/#koth link.
  useEffect(() => {
    // Challenge discovery is asynchronous. Before it resolves every presence
    // flag is false, so canonicalizing then would incorrectly replace #ad with
    // the fallback #koth on a direct page load.
    if (!tabsResolved) return
    if (storedTab !== effectiveTab) setStoredTab(effectiveTab)
    if (requestedTab !== effectiveTab) {
      navigate(`${location.pathname}${location.search}#${effectiveTab}`, { replace: true })
    }
  }, [effectiveTab, location.pathname, location.search, navigate, requestedTab, setStoredTab, storedTab, tabsResolved])

  // The route owns each selected board snapshot. Banner and table consumers
  // receive that snapshot as props instead of mounting drifting timers.
  const {
    adScoreboard,
    error: adScoreboardError,
    mutate: mutateAdScoreboard,
  } = useAdScoreboard(numId, hasAdChallenges && effectiveTab === 'ad')
  const {
    kothScoreboard,
    error: kothScoreboardError,
    mutate: mutateKothScoreboard,
  } = useKothScoreboard(numId, hasKothChallenges && effectiveTab === 'koth')
  // Team details can arrive before the public board. Keep the Jeopardy loader
  // in place and reveal standings with the table or its error state.
  const jeopardyReady = scoreboard != null || scoreboardError != null
  const showRecognition = showTabs
    ? effectiveTab === 'overall'
    : hasAdChallenges || (hasJeopardyChallenges && jeopardyReady)
  const refreshCredits = showCredits && showRecognition
  const {
    combinedScoreboard,
    error: combinedScoreboardError,
    mutate: mutateCombinedScoreboard,
  } = useCombinedScoreboard(numId, (showTabs && effectiveTab === 'overall') || refreshCredits)
  const onOverallTab = effectiveTab === 'overall' && showTabs
  const onAdTab = effectiveTab === 'ad' && hasAdChallenges
  const onKothTab = effectiveTab === 'koth' && hasKothChallenges
  const refreshActiveScoreboard = useCallback(async () => {
    if (onOverallTab) return mutateCombinedScoreboard()
    if (refreshCredits) void mutateCombinedScoreboard()
    if (onAdTab) return mutateAdScoreboard()
    if (onKothTab) return mutateKothScoreboard()
    return mutateJeopardyScoreboard()
  }, [
    mutateAdScoreboard,
    mutateCombinedScoreboard,
    mutateKothScoreboard,
    mutateJeopardyScoreboard,
    onAdTab,
    onKothTab,
    onOverallTab,
    refreshCredits,
  ])
  useScoreboardLiveRefresh(numId, status === GameStatus.OnGoing, refreshActiveScoreboard)
  const frozenView = onOverallTab
    ? combinedScoreboard?.isFrozenView
    : onAdTab
      ? adScoreboard?.isFrozenView
      : onKothTab
        ? kothScoreboard?.isFrozenView
        : scoreboard?.isFrozenView
  const frozenAt = onOverallTab
    ? combinedScoreboard?.freeze
    : onAdTab
      ? adScoreboard?.freeze
      : onKothTab
        ? kothScoreboard?.freeze
        : scoreboard?.freeze

  // Once an event has ended, the returned board is already the final view. Do
  // not promise a future reveal or format a missing freeze timestamp.
  const freezeBanner =
    frozenView && !finished && frozenAt ? (
      <StatusAlert tone="info" iconPath={mdiSnowflake}>
        {t('game.content.frozen_banner', {
          time: frozenAt ? dayjs(frozenAt).format('LLL') : '',
        })}
      </StatusAlert>
    ) : null

  const tabNavbar = showTabs ? (
    <div className={classes.switcherViewport}>
      <SegmentedControl
        className={classes.switcher}
        size="sm"
        value={effectiveTab}
        onChange={(v) => v && setActiveTab(v)}
        aria-label={t('game.content.scoreboard.board_selector', 'Scoreboard type')}
        data={[
          {
            value: 'overall',
            label: (
              <Center style={{ gap: 4 }}>
                <Icon path={mdiScaleBalance} size={0.8} aria-hidden="true" />
                <span>{t('game.content.scoreboard.tab.overall', 'Overall')}</span>
              </Center>
            ),
          },
          ...(hasJeopardyChallenges
            ? [
                {
                  value: 'jeopardy',
                  label: (
                    <Center style={{ gap: 4 }}>
                      <Icon path={mdiFlagOutline} size={0.8} aria-hidden="true" />
                      <span>{t('game.content.scoreboard.tab.jeopardy', 'Jeopardy')}</span>
                    </Center>
                  ),
                },
              ]
            : []),
          ...(hasAdChallenges
            ? [
                {
                  value: 'ad',
                  label: (
                    <Center style={{ gap: 4 }}>
                      <Icon path={mdiSwordCross} size={0.8} aria-hidden="true" />
                      <span className={classes.fullBoardLabel}>
                        {t('game.content.scoreboard.tab.ad', 'Attack & Defense')}
                      </span>
                      <span className={classes.shortBoardLabel} aria-hidden="true">
                        {t('game.content.scoreboard.tab.ad_short', 'A&D')}
                      </span>
                    </Center>
                  ),
                },
              ]
            : []),
          ...(hasKothChallenges
            ? [
                {
                  value: 'koth',
                  label: (
                    <Center style={{ gap: 4 }}>
                      <Icon path={mdiCrown} size={0.8} aria-hidden="true" />
                      <span className={classes.fullBoardLabel}>
                        {t('game.content.scoreboard.tab.koth', 'King of the Hill')}
                      </span>
                      <span className={classes.shortBoardLabel} aria-hidden="true">
                        {t('game.content.scoreboard.tab.koth_short', 'KotH')}
                      </span>
                    </Center>
                  ),
                },
              ]
            : []),
        ]}
      />
    </div>
  ) : null

  const showJeopardy = effectiveTab === 'jeopardy' && hasJeopardyChallenges
  const showAd = effectiveTab === 'ad' && hasAdChallenges
  const showKoth = effectiveTab === 'koth' && hasKothChallenges
  const showOverall = effectiveTab === 'overall' && showTabs
  const recognition = showRecognition && (
    <FirstBloodStandings
      open={showCredits}
      onChange={setShowCredits}
      board={combinedScoreboard}
      error={combinedScoreboardError}
    />
  )

  return (
    <WithNavBar width={GAME_PAGE_CONTENT_WIDTH} competition>
      <WithGameTab
        summary={game?.status === 'Accepted' && !teamInfoError ? <TeamRank teamState={teamState} compact /> : undefined}
      >
        {isMobile ? (
          <Stack>
            {freezeBanner}
            {tabNavbar}
            {recognition}
            {showOverall ? (
              <CombinedScoreboardTable numId={numId} scoreboard={combinedScoreboard} error={combinedScoreboardError} />
            ) : showAd ? (
              <AdScoreboardTable numId={numId} scoreboard={adScoreboard} error={adScoreboardError} />
            ) : showKoth ? (
              <KothScoreboardTable numId={numId} scoreboard={kothScoreboard} error={kothScoreboardError} />
            ) : (
              <MobileScoreboardTable
                paging={scoreboardQuery.paging}
                divisionId={divisionId}
                setDivisionId={setDivisionId}
                scoreboard={scoreboard}
                error={scoreboardError}
              />
            )}
          </Stack>
        ) : (
          <Stack pb="2rem">
            {freezeBanner}
            {tabNavbar}
            {recognition}
            {showOverall ? (
              <CombinedScoreboardTable numId={numId} scoreboard={combinedScoreboard} error={combinedScoreboardError} />
            ) : showAd ? (
              <AdScoreboardTable numId={numId} scoreboard={adScoreboard} error={adScoreboardError} />
            ) : showKoth ? (
              <KothScoreboardTable numId={numId} scoreboard={kothScoreboard} error={kothScoreboardError} />
            ) : (
              <>
                {showJeopardy && <ScoreTimeLine divisionId={divisionId} scoreboard={scoreboard} />}
                <ScoreboardTable
                  paging={scoreboardQuery.paging}
                  divisionId={divisionId}
                  setDivisionId={setDivisionId}
                  scoreboard={scoreboard}
                  error={scoreboardError}
                />
              </>
            )}
          </Stack>
        )}
      </WithGameTab>
    </WithNavBar>
  )
}

export default Scoreboard
