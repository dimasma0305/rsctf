import {
  ActionIcon,
  Anchor,
  Badge,
  Button,
  Code,
  ComboboxItem,
  CopyButton,
  Group,
  Paper,
  Progress,
  ScrollArea,
  Select,
  SelectProps,
  Stack,
  Switch,
  Table,
  Text,
  Tooltip,
  useMantineTheme,
} from '@mantine/core'
import { useDebouncedValue } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import {
  mdiAccountGroupOutline,
  mdiArrowRight,
  mdiCheck,
  mdiChevronTripleRight,
  mdiConsole,
  mdiContentCopy,
  mdiPackageVariantClosedRemove,
  mdiPuzzleOutline,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useEffect, useMemo, useReducer, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { ActionIconWithConfirm } from '@Components/ActionIconWithConfirm'
import { AdminPage } from '@Components/admin/AdminPage'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { ContainerExecModal } from '@Components/admin/ContainerExecModal'
import {
  ADMIN_INSTANCE_PAGE_SIZE,
  INITIAL_ADMIN_INSTANCE_VIEW,
  adminInstancePageQuery,
  mergeAdminInstanceFilterOptions,
  reduceAdminInstanceView,
} from '@Utils/AdminInstanceFilters'
import { ADMIN_INSTANCE_FILTER_OPTIONS_CONFIG, useAdminInstancePollingConfig } from '@Utils/AdminInstancePolling'
import { containerOwnerLabel, hasContainerProxy } from '@Utils/ContainerInstance'
import { useLanguage } from '@Utils/I18n'
import { showErrorMsg } from '@Utils/Shared'
import { HunamizeSize, useChallengeCategoryLabelMap, getProxyUrl } from '@Utils/Shared'
import { SelectOptionContent } from '@Components/ui/SelectOptionContent'
import { tableScrollProps } from '@Components/ui/TableViewport'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import api, {
  ChallengeCategory,
  ContainerInstanceFilterKind,
  ContainerInstanceFilterOptionModel,
  ContainerRuntimeAvailability,
  ContainerRuntimeStatsModel,
} from '@Api'
import classes from '@Styles/Instances.module.css'
import misc from '@Styles/Misc.module.css'
import tableClasses from '@Styles/Table.module.css'

type SelectFilterItemProps = ContainerInstanceFilterOptionModel & ComboboxItem

const SelectTeamItem: SelectProps['renderOption'] = ({ option, checked }) => {
  const { label, id } = option as SelectFilterItemProps

  return (
    <SelectOptionContent checked={checked}>
      <Group gap={0} wrap="nowrap">
        <Text fw={500} size="sm" lineClamp={2} className={misc.wordBreakAll}>
          <Text span c="dimmed">
            {`#${id} `}
          </Text>
          {label}
        </Text>
      </Group>
    </SelectOptionContent>
  )
}

const SelectChallengeItem: SelectProps['renderOption'] = ({ option, checked }) => {
  const { label, id, category } = option as SelectFilterItemProps
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()
  const cateData = challengeCategoryLabelMap.get(category ?? ChallengeCategory.Misc)!
  const theme = useMantineTheme()

  return (
    <SelectOptionContent checked={checked}>
      <Group wrap="nowrap" gap="sm">
        <Icon color={theme.colors[cateData.color][4]} path={cateData.icon} size={1} />
        <Text fw={500} size="sm" lineClamp={2} className={misc.wordBreakAll}>
          <Text span c="dimmed">
            {`#${id} `}
          </Text>
          {label}
        </Text>
      </Group>
    </SelectOptionContent>
  )
}

const barColor = (pct: number) => (pct >= 85 ? 'red' : pct >= 60 ? 'yellow' : 'teal')

const UnavailableStatsValue: FC<{ label: string }> = ({ label }) => (
  <Text size="xs" c="dimmed" ta="center" title={label}>
    <span aria-hidden="true">—</span>
    <span className="app-sr-only">{label}</span>
  </Text>
)

const InstanceCopy = ({ label, value, display = value }: { label: string; value: string; display?: string }) => {
  const { t } = useTranslation()
  const action = t('common.button.copy')
  return (
    <CopyButton value={value}>
      {({ copied, copy }) => (
        <Tooltip
          label={display === value ? action : value}
          events={{ hover: true, focus: true, touch: false }}
          multiline
          maw="min(24rem, 85vw)"
          className={classes.copyHint}
          withArrow
        >
          <Button
            variant="subtle"
            size="xs"
            color={copied ? ACTION_COLORS.positive : ACTION_COLORS.neutral}
            className={classes.copy}
            aria-label={`${action} · ${label} · ${display}`}
            onClick={copy}
            rightSection={<Icon path={copied ? mdiCheck : mdiContentCopy} size={0.65} aria-hidden="true" />}
          >
            {display}
          </Button>
        </Tooltip>
      )}
    </CopyButton>
  )
}

const InstanceStatsCells: FC<{ stats?: ContainerRuntimeStatsModel; live: boolean }> = ({ stats, live }) => {
  const { t } = useTranslation()
  const unavailableLabel = live
    ? t('admin.label.instances.stats_unavailable', 'Runtime metric unavailable')
    : t('admin.label.instances.stats_disabled', 'Live statistics disabled')

  if (!live || !stats || stats.availability === ContainerRuntimeAvailability.Unavailable) {
    return (
      <>
        {['cpu', 'memory', 'network'].map((metric) => (
          <Table.Td key={metric} data-label={t(`admin.label.instances.${metric}`)}>
            <UnavailableStatsValue label={unavailableLabel} />
          </Table.Td>
        ))}
      </>
    )
  }

  const cpu = typeof stats.cpuPercent === 'number' && Number.isFinite(stats.cpuPercent) ? stats.cpuPercent : null
  const memoryUsed =
    typeof stats.memoryUsedBytes === 'number' && Number.isFinite(stats.memoryUsedBytes) ? stats.memoryUsedBytes : null
  const memoryLimit =
    typeof stats.memoryLimitBytes === 'number' && stats.memoryLimitBytes > 0 ? stats.memoryLimitBytes : null
  const memPct = memoryUsed !== null && memoryLimit !== null ? Math.min(100, (memoryUsed / memoryLimit) * 100) : null
  const rx = typeof stats.netRxBytes === 'number' && Number.isFinite(stats.netRxBytes) ? stats.netRxBytes : null
  const tx = typeof stats.netTxBytes === 'number' && Number.isFinite(stats.netTxBytes) ? stats.netTxBytes : null

  return (
    <>
      <Table.Td data-label={t('admin.label.instances.cpu')}>
        {cpu === null ? (
          <UnavailableStatsValue label={unavailableLabel} />
        ) : (
          <Stack gap={2} miw="5rem">
            <Text size="xs" ff="monospace">
              {cpu.toFixed(1)}%
            </Text>
            <Progress aria-hidden="true" value={Math.min(100, cpu)} color={barColor(cpu)} size="xs" />
          </Stack>
        )}
      </Table.Td>
      <Table.Td data-label={t('admin.label.instances.memory')}>
        {memoryUsed === null ? (
          <UnavailableStatsValue label={unavailableLabel} />
        ) : (
          <Stack gap={2} miw="7rem">
            <Text size="xs" ff="monospace">
              {HunamizeSize(memoryUsed)}
              {memoryLimit !== null ? ` / ${HunamizeSize(memoryLimit)}` : ''}
            </Text>
            {memPct === null ? (
              <Text size="xs" c="dimmed">
                {t('admin.label.instances.limit_unavailable', 'Limit unavailable')}
              </Text>
            ) : (
              <Progress aria-hidden="true" value={memPct} color={barColor(memPct)} size="xs" />
            )}
          </Stack>
        )}
      </Table.Td>
      <Table.Td data-label={t('admin.label.instances.network')}>
        {rx === null || tx === null ? (
          <UnavailableStatsValue label={unavailableLabel} />
        ) : (
          <Stack gap={2}>
            <Text size="xs" ff="monospace" c="green">
              ↓ {HunamizeSize(rx)}
            </Text>
            <Text size="xs" ff="monospace" c="blue">
              ↑ {HunamizeSize(tx)}
            </Text>
          </Stack>
        )}
      </Table.Td>
    </>
  )
}

const Instances: FC = () => {
  const [view, dispatchView] = useReducer(reduceAdminInstanceView, INITIAL_ADMIN_INSTANCE_VIEW)
  const [liveStats, setLiveStats] = useState(true)
  const pollingConfig = useAdminInstancePollingConfig(liveStats)
  const instanceQuery = useMemo(() => adminInstancePageQuery(view, liveStats), [liveStats, view])
  const { data: page, mutate, error } = api.admin.useAdminInstancesPage(instanceQuery, pollingConfig)
  // Switching metrics changes the request key. Only reuse the current inventory
  // until it resolves. A page or filter change creates a different view.
  const [toggleSnapshot, setToggleSnapshot] = useState<{ view: typeof view; page: typeof page }>()
  const instances = page ?? (!error && toggleSnapshot?.view === view ? toggleSnapshot.page : undefined)

  const [teamSearch, setTeamSearch] = useState('')
  const [challengeSearch, setChallengeSearch] = useState('')
  const [debouncedTeamSearch] = useDebouncedValue(teamSearch.trim().slice(0, 100), 300)
  const [debouncedChallengeSearch] = useDebouncedValue(challengeSearch.trim().slice(0, 100), 300)
  const teamOptionQuery = useMemo(
    () => ({
      kind: ContainerInstanceFilterKind.Team,
      search: debouncedTeamSearch || undefined,
      count: 50,
    }),
    [debouncedTeamSearch]
  )
  const challengeOptionQuery = useMemo(
    () => ({
      kind: ContainerInstanceFilterKind.Challenge,
      search: debouncedChallengeSearch || undefined,
      count: 50,
    }),
    [debouncedChallengeSearch]
  )
  const {
    data: teamOptionPage,
    error: teamOptionsError,
    isLoading: teamOptionsLoading,
  } = api.admin.useAdminInstanceFilterOptions(teamOptionQuery, ADMIN_INSTANCE_FILTER_OPTIONS_CONFIG)
  const {
    data: challengeOptionPage,
    error: challengeOptionsError,
    isLoading: challengeOptionsLoading,
  } = api.admin.useAdminInstanceFilterOptions(challengeOptionQuery, ADMIN_INSTANCE_FILTER_OPTIONS_CONFIG)

  const [disabled, setDisabled] = useState(false)
  const gameId = instances?.data[0]?.adGameId
  const sharedOps = gameId != null && instances?.data.every((row) => row.adGameId === gameId)
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()

  const { t } = useTranslation()
  const { locale } = useLanguage()

  const teamOptions = useMemo(
    () => mergeAdminInstanceFilterOptions(teamOptionPage?.data ?? [], view.team),
    [teamOptionPage, view.team]
  )
  const challengeOptions = useMemo(
    () => mergeAdminInstanceFilterOptions(challengeOptionPage?.data ?? [], view.challenge),
    [challengeOptionPage, view.challenge]
  )

  const [execTarget, setExecTarget] = useState<{ guid: string; title: string } | null>(null)

  const total = instances?.total ?? 0
  const totalPages = Math.max(1, Math.ceil(total / ADMIN_INSTANCE_PAGE_SIZE))
  const isFiltered = view.team !== null || view.challenge !== null
  useEffect(() => {
    if (instances) dispatchView({ type: 'reconcileTotal', total })
  }, [instances, total])

  const onDelete = async (instanceGuid?: string) => {
    if (!instanceGuid) return

    try {
      setDisabled(true)
      await api.admin.adminDestroyInstance(instanceGuid)

      showNotification({
        color: 'teal',
        message: t('admin.notification.instances.destroyed'),
        icon: <Icon path={mdiCheck} size={1} />,
      })

      if (instances?.data.length === 1 && view.page > 1) {
        dispatchView({ type: 'setPage', page: view.page - 1 })
      } else await mutate()
    } catch (e: any) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  return (
    <AdminPage
      isLoading={!instances}
      headerActions={
        <>
          {sharedOps && (
            <Button
              component={Link}
              to={`/admin/games/${gameId}/adops`}
              variant="default"
              size="xs"
              rightSection={<Icon path={mdiArrowRight} size={0.75} aria-hidden="true" />}
            >
              {t('admin.tab.games.ad_ops')}
            </Button>
          )}
          <Switch
            label={t('admin.label.instances.live_stats')}
            checked={liveStats}
            onChange={(e) => {
              setToggleSnapshot({ view, page: instances })
              setLiveStats(e.currentTarget.checked)
            }}
          />
        </>
      }
      head={
        <>
          <Group className={classes.filters} gap="sm" align="flex-end">
            <Text id="admin-instance-filter-help" className="app-sr-only">
              {t(
                'admin.content.instances.filter_help',
                'Searches include every active instance, not only the visible page.'
              )}
            </Text>
            <Text id="admin-instance-filter-status" className="app-sr-only" role="status" aria-live="polite">
              {t('admin.content.instances.filter_option_status', {
                defaultValue: '{{teams}} team options and {{challenges}} challenge options found.',
                teams: teamOptionPage?.total ?? 0,
                challenges: challengeOptionPage?.total ?? 0,
              })}
            </Text>
            <Select
              className={classes.filter}
              label={t('common.label.team')}
              aria-label={t('admin.label.instances.team_filter', 'Filter instances by team')}
              aria-describedby="admin-instance-filter-help admin-instance-filter-status"
              searchable
              clearable
              placeholder={t('admin.placeholder.instances.teams.select')}
              value={view.team === null ? null : String(view.team.id)}
              searchValue={teamSearch}
              onSearchChange={setTeamSearch}
              onChange={(id) => {
                const option = id === null ? null : (teamOptions.find((item) => item.id === Number(id)) ?? null)
                dispatchView({ type: 'setTeam', option })
                if (id === null) setTeamSearch('')
              }}
              leftSection={<Icon path={mdiAccountGroupOutline} size={1} />}
              nothingFoundMessage={
                teamOptionsLoading
                  ? t('common.content.loading', 'Loading…')
                  : teamOptionsError
                    ? t(
                        'admin.content.instances.filter_options_unavailable',
                        'Filter options are temporarily unavailable.'
                      )
                    : t('admin.placeholder.instances.teams.not_found')
              }
              renderOption={SelectTeamItem}
              filter={({ options }) => options}
              data={teamOptions.map((option) => ({ ...option, value: String(option.id) }) as ComboboxItem)}
            />
            <Select
              className={classes.filter}
              label={t('common.label.challenge')}
              aria-label={t('admin.label.instances.challenge_filter', 'Filter instances by challenge')}
              aria-describedby="admin-instance-filter-help admin-instance-filter-status"
              searchable
              clearable
              placeholder={t('admin.placeholder.instances.challenges.select')}
              value={view.challenge === null ? null : String(view.challenge.id)}
              searchValue={challengeSearch}
              onSearchChange={setChallengeSearch}
              onChange={(id) => {
                const option = id === null ? null : (challengeOptions.find((item) => item.id === Number(id)) ?? null)
                dispatchView({ type: 'setChallenge', option })
                if (id === null) setChallengeSearch('')
              }}
              leftSection={<Icon path={mdiPuzzleOutline} size={1} />}
              nothingFoundMessage={
                challengeOptionsLoading
                  ? t('common.content.loading', 'Loading…')
                  : challengeOptionsError
                    ? t(
                        'admin.content.instances.filter_options_unavailable',
                        'Filter options are temporarily unavailable.'
                      )
                    : t('admin.placeholder.instances.challenges.not_found')
              }
              renderOption={SelectChallengeItem}
              filter={({ options }) => options}
              data={challengeOptions.map((option) => ({ ...option, value: String(option.id) }) as ComboboxItem)}
            />
            <Button
              variant="default"
              disabled={!isFiltered && !teamSearch && !challengeSearch}
              onClick={() => {
                dispatchView({ type: 'setTeam', option: null })
                dispatchView({ type: 'setChallenge', option: null })
                setTeamSearch('')
                setChallengeSearch('')
              }}
            >
              {t('common.workspace.reset_filters')}
            </Button>
          </Group>

          <Group gap="md" className={classes.results}>
            <Text size="sm" aria-live="polite">
              {instances ? (
                <Trans
                  i18nKey={isFiltered ? 'admin.content.instances.filtered_stats' : 'admin.content.instances.stats'}
                  values={{ count: total }}
                >
                  _<Code>_</Code>_
                </Trans>
              ) : (
                t('common.content.loading', 'Loading…')
              )}
            </Text>
            {totalPages > 1 && (
              <ResultPagination
                label={t('common.pagination.label', 'Pagination')}
                value={view.page}
                total={totalPages}
                onChange={(page) => dispatchView({ type: 'setPage', page })}
              />
            )}
          </Group>
        </>
      }
    >
      <Paper withBorder w="100%">
        <ScrollArea
          {...tableScrollProps}
          className={classes.inventory}
          viewportProps={{
            role: 'region',
            tabIndex: 0,
            'aria-label': t('admin.content.instances.scroll_label', 'Scrollable active challenge instances'),
          }}
        >
          <Table className={tableClasses.table} horizontalSpacing="md" verticalSpacing="sm">
            <Table.Caption className="app-sr-only">
              {t('admin.content.instances.table_caption', 'Active challenge instances')}
            </Table.Caption>
            <Table.Thead>
              <Table.Tr>
                <Table.Th scope="col">{t('common.label.team')}</Table.Th>
                <Table.Th scope="col">{t('common.label.challenge')}</Table.Th>
                <Table.Th scope="col">{t('admin.label.instances.entry')}</Table.Th>
                {!sharedOps && <Table.Th scope="col">{t('admin.label.instances.life_cycle')}</Table.Th>}
                <Table.Th scope="col">{t('admin.label.instances.cpu')}</Table.Th>
                <Table.Th scope="col">{t('admin.label.instances.memory')}</Table.Th>
                <Table.Th scope="col">{t('admin.label.instances.network')}</Table.Th>
                <Table.Th scope="col">{t('admin.label.instances.container_id')}</Table.Th>
                {!sharedOps && (
                  <Table.Th scope="col">
                    <span className="app-sr-only">{t('common.label.action', 'Actions')}</span>
                  </Table.Th>
                )}
              </Table.Tr>
            </Table.Thead>
            <Table.Tbody>
              {(instances?.data ?? []).map((inst) => {
                const isAd = inst.adServiceId != null
                const color = challengeCategoryLabelMap.get(inst.challenge?.category ?? ChallengeCategory.Misc)!.color
                const ownerLabel = containerOwnerLabel(inst, {
                  shared: t('admin.label.instances.owner.shared', 'Shared (all teams)'),
                  adminTest: t('admin.label.instances.owner.admin_test', 'Admin test'),
                  exercise: t('admin.label.instances.owner.exercise', 'Exercise'),
                  unassigned: t('admin.label.instances.owner.unassigned', 'Unassigned'),
                })
                const id = isAd ? inst.containerId : inst.containerGuid
                const entry = inst.ip && inst.port ? `${inst.ip}:${inst.port}` : null
                return (
                  <Table.Tr key={isAd ? `ad-${inst.adServiceId}` : inst.containerGuid}>
                    <Table.Td className={classes.identity}>
                      <Text size="sm" fw={600}>
                        {ownerLabel}
                      </Text>
                    </Table.Td>
                    <Table.Td className={classes.identity}>
                      <Group gap="xs">
                        <Text size="sm">
                          {inst.challenge?.title ?? t('admin.label.instances.challenge_unassigned', 'Unassigned')}
                        </Text>
                        {sharedOps && (
                          <Badge size="xs" variant="light">
                            {t('challenge.badge.ad', 'A&D')}
                          </Badge>
                        )}
                      </Group>
                    </Table.Td>
                    <Table.Td data-label={t('admin.label.instances.entry')}>
                      {entry ? <InstanceCopy value={entry} label={t('admin.label.instances.entry')} /> : '—'}
                    </Table.Td>
                    {!sharedOps && (
                      <Table.Td data-label={t('admin.label.instances.life_cycle')}>
                        {isAd ? (
                          <Badge variant="light">{t('challenge.badge.ad', 'A&D')}</Badge>
                        ) : (
                          <Group wrap="nowrap" gap="xs">
                            <Badge size="xs" color={color} variant="dot">
                              {dayjs(inst.startedAt).locale(locale).format('SL HH:mm')}
                            </Badge>
                            <Icon path={mdiChevronTripleRight} size={1} />
                            <Badge size="xs" color={color} variant="dot">
                              {dayjs(inst.expectStopAt).locale(locale).format('SL HH:mm')}
                            </Badge>
                          </Group>
                        )}
                      </Table.Td>
                    )}
                    <InstanceStatsCells stats={inst.runtimeStats} live={liveStats} />
                    <Table.Td data-label={t('admin.label.instances.container_id')}>
                      {id && (
                        <InstanceCopy
                          label={t('admin.label.instances.container_id')}
                          value={id}
                          display={id.length > 12 ? `${id.slice(0, 12)}…` : id}
                        />
                      )}
                      {hasContainerProxy(inst) && (
                        <InstanceCopy
                          label={t('admin.label.instances.copy_proxy_url')}
                          display={t('admin.label.instances.copy_proxy_url')}
                          value={getProxyUrl(inst.containerGuid)}
                        />
                      )}
                    </Table.Td>
                    {!sharedOps && (
                      <Table.Td align="right">
                        {isAd ? (
                          <Anchor component={Link} to={`/admin/games/${inst.adGameId}/adops`} size="sm">
                            {t('admin.tab.games.ad_ops')}
                          </Anchor>
                        ) : (
                          <Group wrap="nowrap" gap="xs" justify="right">
                            <Tooltip label={t('admin.button.exec.open')} withArrow position="left">
                              <ActionIcon
                                color={ACTION_COLORS.neutral}
                                disabled={!inst.containerGuid}
                                aria-label={t('admin.button.exec.open')}
                                onClick={() =>
                                  inst.containerGuid &&
                                  setExecTarget({
                                    guid: inst.containerGuid,
                                    title: `${ownerLabel} - ${inst.challenge?.title ?? ''}`,
                                  })
                                }
                              >
                                <Icon path={mdiConsole} size={1} />
                              </ActionIcon>
                            </Tooltip>
                            <ActionIconWithConfirm
                              iconPath={mdiPackageVariantClosedRemove}
                              color={ACTION_COLORS.destructive}
                              confirmLabel={t('admin.button.challenges.test_container.destroy')}
                              message={t('admin.content.instances.destroy', {
                                name: inst.containerGuid?.slice(0, 8),
                              })}
                              disabled={disabled}
                              onClick={() => onDelete(inst.containerGuid)}
                            />
                          </Group>
                        )}
                      </Table.Td>
                    )}
                  </Table.Tr>
                )
              })}
              {instances?.data.length === 0 && (
                <Table.Tr>
                  <Table.Td colSpan={9}>
                    <Text ta="center" c="dimmed" py="lg">
                      {isFiltered
                        ? t('admin.content.instances.no_filtered_results', 'No active instances match these filters.')
                        : t('common.content.no_data', 'No data')}
                    </Text>
                  </Table.Td>
                </Table.Tr>
              )}
            </Table.Tbody>
          </Table>
        </ScrollArea>
      </Paper>
      <ContainerExecModal
        containerGuid={execTarget?.guid ?? null}
        containerTitle={execTarget?.title}
        opened={execTarget != null}
        onClose={() => setExecTarget(null)}
      />
    </AdminPage>
  )
}

export default Instances
