import { ActionIcon, Anchor, Button, Group, Kbd, Select, Stack, Text } from '@mantine/core'
import { mdiArrowRight, mdiChevronRight, mdiMagnify } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, Fragment, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate } from 'react-router'
import { AccessibleModal } from '@Components/AccessibleModal'
import {
  getAdminEventContext,
  getEventAdminSections,
  getSettingsSection,
  SETTINGS_SECTIONS,
} from '@Components/admin/navigation'
import { getAdminNavigation, PRIMARY_NAVIGATION, canAccessNavigationItem } from '@Components/navigation'
import { SearchInput } from '@Components/ui/SearchInput'
import { searchNavigation } from '@Utils/NavigationSearch'
import { useIsMobile } from '@Utils/ThemeOverride'
import { useConfig } from '@Hooks/useConfig'
import { useUser } from '@Hooks/useUser'
import { isPlatformAdmin } from '@Utils/AccountRoles'
import api from '@Api'
import classes from '@Styles/WorkspaceBar.module.css'

/** Read the event the page already loaded. The breadcrumb never starts its own request. */
const CACHED_EVENT_READ = {
  refreshInterval: 0,
  revalidateIfStale: false,
  revalidateOnFocus: false,
  revalidateOnMount: false,
  revalidateOnReconnect: false,
}

export const WorkspaceBar: FC = () => {
  const { t } = useTranslation()
  const location = useLocation()
  const navigate = useNavigate()
  const isMobile = useIsMobile()
  const { user } = useUser()
  const { config } = useConfig()
  const [opened, setOpened] = useState(false)
  const [query, setQuery] = useState('')
  const resultsRef = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const isAdmin = location.pathname.startsWith('/admin/')
  const eventId = location.pathname.match(/^\/(?:admin\/)?games\/(\d+)(?:\/|$)/)?.[1]
  const { data: event } = api.game.useGameGame(Number(eventId ?? 0), CACHED_EVENT_READ, Boolean(eventId) && !isAdmin)
  const context = getAdminEventContext(location.pathname)
  const items = useMemo(
    () =>
      [
        ...(context
          ? getEventAdminSections(user).map((item) => ({
              ...item,
              link: `/admin/games/${context.id}/${item.path}`,
              title: t(item.label, item.fallback),
              section: t('common.workspace.event_id', 'Event #{{id}}', { id: context.id }),
              keywords: '',
            }))
          : []),
        ...getAdminNavigation(user).map((item) => ({
          ...item,
          link: `/admin/${item.path}`,
          title: t(item.label, item.fallback),
          section: t('common.workspace.admin', 'Administration'),
          keywords: '',
        })),
        ...(isPlatformAdmin(user?.role)
          ? SETTINGS_SECTIONS.map((item) => ({
              ...item,
              link: `/admin/settings#section=${item.key}`,
              title: t(`admin.content.settings.nav.${item.key}`),
              section: t('admin.tab.settings'),
            }))
          : []),
        ...PRIMARY_NAVIGATION.filter(
          (item) => !item.admin && canAccessNavigationItem(item, user, config.donationsEnabled)
        ).map((item) => ({
          ...item,
          title: t(item.label),
          section: t('common.workspace.player', 'Player workspace'),
          keywords: '',
        })),
      ].sort(
        (a, b) => Number(a.link.startsWith('/admin/') !== isAdmin) - Number(b.link.startsWith('/admin/') !== isAdmin)
      ),
    [user, config.donationsEnabled, t, context?.id, isAdmin]
  )
  const results = searchNavigation(items, query)
  const resultGroups = Map.groupBy(results, (item) => item.section)
  const openSearch = useCallback(() => {
    setQuery('')
    setOpened(true)
  }, [])
  const active = items
    .filter(
      (item) => location.pathname === item.link || (item.link !== '/' && location.pathname.startsWith(`${item.link}/`))
    )
    .sort((a, b) => b.link.length - a.link.length)[0]

  const adminPages = getAdminNavigation(user)
  const adminPage = adminPages.find(
    (item) => location.pathname === `/admin/${item.path}` || location.pathname.startsWith(`/admin/${item.path}/`)
  )
  const adminCrumbs = [
    {
      link: isPlatformAdmin(user?.role) ? '/admin/dashboard' : '/admin/games',
      title: t('common.workspace.admin', 'Administration'),
    },
    ...(adminPage ? [{ link: `/admin/${adminPage.path}`, title: t(adminPage.label, adminPage.fallback) }] : []),
    ...(context
      ? [
          {
            link: `/admin/games/${context.id}/info`,
            title: t('common.workspace.event_id', 'Event #{{id}}', { id: context.id }),
          },
        ]
      : []),
    ...(context?.section
      ? [
          {
            link: `/admin/games/${context.id}/${context.section.path}`,
            title: t(context.section.label, context.section.fallback),
          },
        ]
      : []),
    ...(context?.challengeId
      ? [
          {
            link: `/admin/games/${context.id}/challenges/${context.challengeId}`,
            title: t('admin.navigation.challenge_id', { id: context.challengeId }),
          },
        ]
      : []),
    ...(context?.flags ? [{ link: location.pathname, title: t('admin.navigation.flags_files') }] : []),
    ...(location.pathname === '/admin/settings' && location.search
      ? [
          {
            link: location.pathname + location.search,
            title: t(`admin.content.settings.nav.${getSettingsSection(location.search)}`),
          },
        ]
      : []),
  ]

  const playerCrumbs = [
    { link: '/', title: t('common.workspace.player', 'Player workspace') },
    ...(active ? [{ link: active.link, title: active.title }] : []),
    ...(/^\/account\/(?:profile|stats)$/.test(location.pathname)
      ? [{ link: location.pathname, title: t('account.title.profile') }]
      : []),
    ...(eventId
      ? [
          {
            link: `/games/${eventId}`,
            title: event?.title || t('common.workspace.event_id', 'Event #{{id}}', { id: eventId }),
          },
        ]
      : []),
  ]
  const crumbs = isAdmin ? adminCrumbs : playerCrumbs
  // A page without its own crumb (a post, the profile) keeps its parent as a link.
  const isCurrentCrumb = (index: number) =>
    index === crumbs.length - 1 && (isAdmin || crumbs[index].link === location.pathname)

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k' && !event.altKey && !event.isComposing) {
        // Never cover a confirmation, challenge, or credential dialog.
        const visibleDialog = Array.from(document.querySelectorAll('[role="dialog"], dialog[open]')).some(
          (dialog) => dialog.getClientRects().length > 0
        )
        if (!opened && visibleDialog) return
        event.preventDefault()
        if (opened) setOpened(false)
        else openSearch()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [opened, openSearch])

  useEffect(() => {
    setOpened(false)
    setQuery('')
  }, [location.pathname, location.search])

  return (
    <>
      <div className={classes.bar} data-workspace-bar>
        {isMobile && isAdmin && !context ? (
          <Select
            className={classes.mobileSection}
            aria-label={t('interface.navigation.admin_section')}
            allowDeselect={false}
            searchable={adminPages.length > 6}
            value={adminPage?.path ?? null}
            data={adminPages.map((page) => ({ value: page.path, label: t(page.label, page.fallback) }))}
            onChange={(path) => path && navigate(`/admin/${path}`)}
          />
        ) : (
          <nav
            aria-label={t('common.workspace.breadcrumbs', 'Breadcrumbs')}
            className={classes.breadcrumbs}
          >
            {crumbs.map((crumb, index) => (
              <Fragment key={`${index}-${crumb.link}`}>
                {index > 0 && <Icon path={mdiChevronRight} size={0.65} aria-hidden="true" />}
                {isCurrentCrumb(index) ? (
                  <Text size="xs" aria-current="page" title={crumb.title}>
                    {crumb.title}
                  </Text>
                ) : (
                  <Anchor component={Link} to={crumb.link}>
                    {crumb.title}
                  </Anchor>
                )}
              </Fragment>
            ))}
          </nav>
        )}
        {isMobile ? (
          <ActionIcon
            size="xl"
            className={classes.trigger}
            aria-label={t('common.workspace.search_label', 'Search pages')}
            aria-haspopup="dialog"
            aria-keyshortcuts="Control+k Meta+k"
            onClick={openSearch}
          >
            <Icon path={mdiMagnify} size={0.9} aria-hidden="true" />
          </ActionIcon>
        ) : (
          <Button
            variant="subtle"
            className={classes.trigger}
            leftSection={<Icon path={mdiMagnify} size={0.85} aria-hidden="true" />}
            rightSection={
              <Kbd className={classes.shortcut} aria-hidden="true">
                Ctrl / ⌘ K
              </Kbd>
            }
            onClick={openSearch}
            aria-haspopup="dialog"
            aria-keyshortcuts="Control+k Meta+k"
          >
            {t('common.workspace.search_label', 'Search pages')}
          </Button>
        )}
      </div>
      <AccessibleModal
        opened={opened}
        onClose={() => setOpened(false)}
        title={t('common.workspace.quick_navigation', 'Go to a page')}
        size="lg"
        classNames={{ body: classes.searchBody }}
        closeButtonProps={{ 'aria-label': t('common.button.close', 'Close') }}
      >
        <Stack gap="xs">
          <SearchInput
            inputRef={searchRef}
            visibleLabel
            data-autofocus
            label={t('common.workspace.search_label', 'Search pages')}
            placeholder={t('common.workspace.search_placeholder', 'Events, teams, settings…')}
            value={query}
            autoComplete="off"
            spellCheck={false}
            aria-controls="workspace-search-results"
            onChange={setQuery}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return
              const links = resultsRef.current?.querySelectorAll<HTMLAnchorElement>('a')
              if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                event.preventDefault()
                links?.[event.key === 'ArrowDown' ? 0 : links.length - 1]?.focus()
              } else if (event.key === 'Enter' && links?.length) {
                event.preventDefault()
                links[0].click()
              }
            }}
          />
          <Text size="xs" c="dimmed" role="status" aria-atomic="true">
            {t('common.workspace.result_count', '{{count}} pages', { count: results.length })}
          </Text>
          <div
            ref={resultsRef}
            id="workspace-search-results"
            className={classes.results}
            onKeyDown={(event) => {
              if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
              const links = Array.from(resultsRef.current?.querySelectorAll<HTMLAnchorElement>('a') ?? [])
              const current = links.indexOf(document.activeElement as HTMLAnchorElement)
              if (current < 0 || !links.length) return
              event.preventDefault()
              const next =
                event.key === 'Home'
                  ? 0
                  : event.key === 'End'
                    ? links.length - 1
                    : current + (event.key === 'ArrowDown' ? 1 : -1)
              if (next < 0 || next >= links.length) searchRef.current?.focus()
              else links[next]?.focus()
            }}
          >
            {Array.from(resultGroups, ([section, pages]) => (
              <div key={section} className={classes.resultGroup} role="group" aria-label={section}>
                <Text size="xs" fw={650} c="dimmed" className={classes.groupLabel}>
                  {section}
                </Text>
                {pages.map((item) => (
                  <Link
                    key={item.link}
                    to={item.link}
                    className={classes.result}
                    onClick={() => setOpened(false)}
                    aria-current={
                      item.link === location.pathname + (item.link.includes('?') ? location.search : '')
                        ? 'page'
                        : undefined
                    }
                  >
                    <Icon path={item.icon} size={0.95} aria-hidden="true" />
                    <Text component="span" size="sm" fw={600} className={classes.resultTitle}>
                      {item.title}
                    </Text>
                    <Icon className={classes.arrow} path={mdiArrowRight} size={0.75} aria-hidden="true" />
                  </Link>
                ))}
              </div>
            ))}
            {!results.length && (
              <Text size="sm" c="dimmed" py="lg">
                {t('common.workspace.no_results', 'No matching pages. Try a different name.')}
              </Text>
            )}
          </div>
          <Group gap="md" className={classes.searchHelp} aria-hidden="true">
            <span>
              <Kbd>↑</Kbd> <Kbd>↓</Kbd> {t('common.workspace.navigate', 'Navigate')}
            </span>
            <span>
              <Kbd>Enter</Kbd> {t('common.workspace.open_page', 'Open page')}
            </span>
            <span>
              <Kbd>Esc</Kbd>
              {query && <span className={classes.clearHint}>{t('common.workspace.clear_search', 'Clear search')}</span>}
              <span className={classes.closeHint}>{t('common.button.close', 'Close')}</span>
            </span>
          </Group>
        </Stack>
      </AccessibleModal>
    </>
  )
}
