import { Button, LoadingOverlay, Stack, Tabs } from '@mantine/core'
import {
  mdiCodeBraces,
  mdiFlag,
  mdiLightningBolt,
  mdiPackageVariant,
  mdiTableArrowDown,
  mdiRobotOutline,
  mdiShieldSearch,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import React, { FC, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation, useNavigate, useParams } from 'react-router'
import { WithGameTab } from '@Components/WithGameTab'
import { GAME_PAGE_CONTENT_WIDTH, WithNavBar } from '@Components/WithNavbar'
import { WithRole } from '@Components/WithRole'
import { downloadBlob } from '@Utils/ApiHelper'
import { DEFAULT_LOADING_OVERLAY } from '@Utils/Shared'
import { useGame } from '@Hooks/useGame'
import api, { Role } from '@Api'
import classes from '@Styles/WithGameMonitor.module.css'

interface WithGameMonitorProps extends React.PropsWithChildren {
  isLoading?: boolean
}

export const WithGameMonitor: FC<WithGameMonitorProps> = ({ children, isLoading }) => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')

  const navigate = useNavigate()
  const location = useLocation()
  const { t } = useTranslation()

  const pages = [
    { icon: mdiLightningBolt, title: t('game.tab.monitor.events'), path: 'events' },
    { icon: mdiFlag, title: t('game.tab.monitor.submissions'), path: 'submissions' },
    { icon: mdiShieldSearch, title: t('game.tab.monitor.cheat'), path: 'cheatcheck' },
    { icon: mdiPackageVariant, title: t('game.tab.monitor.traffic'), path: 'traffic' },
    { icon: mdiRobotOutline, title: t('game.tab.monitor.ai_chats', 'AI chats'), path: 'ai-chats' },
    { icon: mdiCodeBraces, title: t('game.tab.monitor.solvers', 'Solvers'), path: 'solvers' },
  ]
  // Shares WithGameTab's game read. Opt-in review routes stay reachable after
  // their event switch is turned off so saved evidence remains readable.
  const { game } = useGame(numId)
  const optInTabs: Record<string, boolean | undefined> = {
    'ai-chats': game?.aiChatLinksEnabled,
    solvers: game?.solverUploadsEnabled,
  }

  const routeTab = pages.find((page) => location.pathname.endsWith(page.path))?.path
  const activeTab = routeTab ?? pages[0].path
  const visiblePages = pages.filter(
    (page) => !(page.path in optInTabs) || optInTabs[page.path] === true || activeTab === page.path
  )
  const [exporting, setExporting] = useState(false)
  const monitorTabsRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!routeTab) navigate(`/games/${id}/monitor/${activeTab}`, { replace: true })
  }, [activeTab, id, navigate, routeTab])

  useLayoutEffect(() => {
    const scroller = monitorTabsRef.current
    const activeItem = scroller?.querySelector<HTMLElement>('[role="tab"][data-active]')
    if (!scroller || !activeItem) return

    const viewport = scroller.getBoundingClientRect()
    const item = activeItem.getBoundingClientRect()
    const overflow =
      item.left < viewport.left
        ? item.left - viewport.left
        : item.right > viewport.right
          ? item.right - viewport.right
          : 0
    if (overflow !== 0) scroller.scrollTo({ left: Math.max(0, scroller.scrollLeft + overflow), behavior: 'auto' })
  }, [activeTab, visiblePages.length])

  const onDownloadScoreboardSheet = () =>
    downloadBlob(
      `monitor:scoreboard:${numId}`,
      () => api.game.gameScoreboardSheet(numId, { format: 'blob' }),
      setExporting,
      t,
      `Scoreboard_${numId}_${Date.now()}.xlsx`
    )

  return (
    <WithNavBar width={GAME_PAGE_CONTENT_WIDTH} competition>
      <WithRole requiredRole={Role.Monitor}>
        <WithGameTab>
          <Tabs
            variant="pills"
            radius="md"
            value={activeTab}
            activateTabWithKeyboard={false}
            onChange={(value) => {
              if (value && value !== activeTab) navigate(`/games/${id}/monitor/${value}`)
            }}
            classNames={{ list: classes.tabList, tab: classes.tab, tabLabel: classes.label, tabSection: classes.icon }}
          >
            <div className={classes.toolbar}>
              <Tabs.List ref={monitorTabsRef} aria-label={t('game.tab.monitor.index')}>
                {visiblePages.map((page) => (
                  <Tabs.Tab
                    key={page.path}
                    leftSection={<Icon path={page.icon} size={0.8} aria-hidden="true" />}
                    value={page.path}
                  >
                    {page.title}
                  </Tabs.Tab>
                ))}
              </Tabs.List>
              <Button
                loading={exporting}
                aria-busy={exporting}
                variant="default"
                className={classes.exportButton}
                leftSection={<Icon path={mdiTableArrowDown} size={0.85} aria-hidden="true" />}
                onClick={onDownloadScoreboardSheet}
              >
                {t('game.button.export_scoreboard')}
              </Button>
            </div>
            <Tabs.Panel value={activeTab} pt="sm" aria-busy={isLoading || undefined}>
              <Stack w="100%" pos="relative" style={{ containerType: 'inline-size' }}>
                <LoadingOverlay visible={isLoading ?? false} overlayProps={DEFAULT_LOADING_OVERLAY} />
                {children}
              </Stack>
            </Tabs.Panel>
          </Tabs>
        </WithGameTab>
      </WithRole>
    </WithNavBar>
  )
}
