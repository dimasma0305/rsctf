import { Badge, Button, Group, Stack, Table, Tabs, Text, Title, VisuallyHidden } from '@mantine/core'
import { mdiChartBox, mdiChevronDown, mdiFileSearchOutline, mdiFlagVariant, mdiRefresh, mdiShieldSearch } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { WithGameMonitor } from '@Components/WithGameMonitor'
import { CheatInfo } from '@Components/monitor/CheatInfo'
import { CheatSubmissionLog } from '@Components/monitor/CheatSubmissionLog'
import { HoneypotActivity } from '@Components/monitor/HoneypotActivity'
import { initialFilters, type IncidentTeam } from '@Components/monitor/reviewQueue'
import { LoadingState } from '@Components/ui/LoadingState'
import { STATUS_TONES, StatusAlert, type StatusTone } from '@Components/ui/StatusAlert'
import { TableViewport } from '@Components/ui/TableViewport'
import { isCheatReportStale } from '@Utils/AntiCheat'
import { showErrorMsg, showSuccessMsg, tryGetErrorMsg } from '@Utils/Shared'
import { useIsMobile } from '@Utils/ThemeOverride'
import { useAntiCheatReport } from '@Hooks/useAntiCheatReport'
import { useUrlTab } from '@Hooks/useUrlTab'
import { useUser } from '@Hooks/useUser'
import { isPlatformAdmin } from '@Utils/AccountRoles'
import api, { DetectorCapability } from '@Api'
import classes from './CheatCheck.module.css'

const detectorTones: Record<DetectorCapability['status'], StatusTone> = {
  active: 'success',
  background: 'info',
  telemetryOnly: 'warning',
  unimplemented: 'neutral',
}

const detectorStatusFallback: Record<DetectorCapability['status'], string> = {
  active: 'Active',
  background: 'Background',
  telemetryOnly: 'Telemetry only',
  unimplemented: 'Unavailable',
}

const detectorScopeFallback: Record<DetectorCapability['scope'], string> = {
  allGames: 'All games',
  jeopardy: 'Jeopardy',
  jeopardyContainers: 'Jeopardy containers',
  platform: 'Platform',
}

const CheatCheck: FC = () => {
  const { id } = useParams()
  return <GameReview key={id} numId={parseInt(id!)} />
}

const GameReview: FC<{ numId: number }> = ({ numId }) => {
  const { t, i18n } = useTranslation()
  const { user } = useUser()
  const isMobile = useIsMobile()
  const isAdmin = isPlatformAdmin(user?.role)
  const [activeTab, handleTabChange] = useUrlTab(
    'tab',
    isAdmin ? ['analysis', 'submissions', 'honeypot'] : ['analysis', 'submissions'],
    'analysis'
  )
  const [rescanning, setRescanning] = useState(false)
  // Keep filters in this event's workspace. No search terms or participant identifiers go in the URL.
  const [globalSearch, setGlobalSearch] = useState('')
  const [filters, setFilters] = useState(initialFilters)
  const [teamFilter, setTeamFilter] = useState<IncidentTeam | null>(null)
  const incidentTab = useRef<HTMLButtonElement>(null)
  const openIncidents = (team: IncidentTeam) => {
    setTeamFilter(team)
    handleTabChange('submissions')
    requestAnimationFrame(() => incidentTab.current?.focus())
  }

  // Admin-only: rescan every solver upload and writeup for agent traces with
  // the current signature list. Runs in the background on the server.
  const rescanUploads = async () => {
    if (rescanning) return
    setRescanning(true)
    try {
      const { data } = await api.admin.adminRescanAgentArtifacts(numId)
      showSuccessMsg(
        data.started
          ? t(
              'game.content.cheat.rescan_started',
              'Rescan started. New agent-trace findings appear here as files are scanned; refresh in a moment.'
            )
          : t('game.content.cheat.rescan_running', 'A rescan of this event is already running.')
      )
    } catch (rescanError) {
      showErrorMsg(rescanError, t)
    } finally {
      setRescanning(false)
    }
  }

  const { data: report, isLoading, isValidating, error, mutate } = useAntiCheatReport(numId, activeTab === 'analysis')
  const refresh = () => void mutate()
  const lastReconciledAt = report?.lastReconciledAt
  const reportIsStale = isCheatReportStale(report)
  const formatReportTime = (value: number | null | undefined) =>
    value != null && Number.isFinite(value)
      ? new Intl.DateTimeFormat(i18n.resolvedLanguage, {
          dateStyle: 'medium',
          timeStyle: 'medium',
        }).format(new Date(value))
      : null
  const lastEvaluated = formatReportTime(lastReconciledAt) ?? t('game.content.cheat.not_evaluated', 'Not evaluated yet')
  const oldestPending = formatReportTime(report?.oldestPendingAt)
  const pendingJobs = report?.pendingJobs ?? 0
  const finalizing = report?.evidenceClosedAt != null && report?.sealedAt == null
  const capabilityCounts = report?.detectorCapabilities?.reduce(
    (counts, detector) => {
      counts[detector.status] += 1
      return counts
    },
    { active: 0, background: 0, telemetryOnly: 0, unimplemented: 0 }
  )

  return (
    <WithGameMonitor>
      <Stack gap="sm" w="100%" miw={0}>
        <header className={classes.header}>
          <div className={classes.heading}>
            <Group gap="xs">
              <Title order={2} size="h3" id="cheat-report-title">
                {t('game.title.cheat_check', 'Cheat Analysis')}
              </Title>
              {report?.sealedAt != null && (
                <Badge color={STATUS_TONES.success.color} variant="light">
                  {t('game.content.cheat.final_sealed', 'Final evidence sealed')}
                </Badge>
              )}
              {finalizing && (
                <Badge color={STATUS_TONES.warning.color} variant="light">
                  {t('game.content.cheat.finalizing', 'Final reconciliation pending')}
                </Badge>
              )}
            </Group>
            <Text size="sm" c="var(--app-text-secondary)">
              {t('game.content.cheat.subtitle', 'No single signal proves cheating. Review the evidence before acting.')}
            </Text>
          </div>
          {activeTab === 'analysis' && (
            <div className={classes.actions}>
              <Text
                size="xs"
                c={reportIsStale ? 'var(--app-warning-text)' : 'var(--app-text-muted)'}
                role="status"
                aria-live="polite"
                aria-atomic="true"
              >
                {t('game.content.cheat.last_evaluated', 'Last evaluated: {{time}}', { time: lastEvaluated })}
              </Text>
              <Button
                size="xs"
                variant="default"
                leftSection={<Icon path={mdiRefresh} size={0.7} aria-hidden />}
                onClick={refresh}
                loading={isValidating}
              >
                {t('common.button.refresh', 'Refresh')}
              </Button>
              {isAdmin && (
                <Button
                  size="xs"
                  variant="subtle"
                  leftSection={<Icon path={mdiFileSearchOutline} size={0.7} aria-hidden />}
                  onClick={() => void rescanUploads()}
                  loading={rescanning}
                  title={t(
                    'game.content.cheat.rescan_hint',
                    'Scan every solver upload and writeup of this event for AI agent traces with the current signatures'
                  )}
                  data-agent-rescan
                >
                  {t('game.content.cheat.rescan', 'Rescan uploads')}
                </Button>
              )}
            </div>
          )}
        </header>

        {error && report && (
          <StatusAlert
            tone="warning"
            title={t('game.content.cheat.refresh_failed', 'Refresh failed — showing the last report')}
          >
            {tryGetErrorMsg(error, t)}
          </StatusAlert>
        )}

        {!error && report && reportIsStale && (
          <StatusAlert tone="warning" title={t('game.content.cheat.report_stale', 'This report is stale')}>
            {t(
              'game.content.cheat.report_stale_detail',
              'Refresh the report before using its signals to make a participation decision.'
            )}
          </StatusAlert>
        )}

        {report?.lastError && (
          <StatusAlert
            tone="error"
            title={t('game.content.cheat.reconciliation_failed', 'Detector reconciliation failed')}
          >
            <Text size="sm">{report.lastError}</Text>
          </StatusAlert>
        )}

        {pendingJobs > 0 && (
          <StatusAlert
            tone="warning"
            role="status"
            title={t('game.content.cheat.pending_jobs', '{{count}} evaluation jobs pending', {
              count: pendingJobs,
            })}
          >
            {oldestPending
              ? t('game.content.cheat.oldest_pending', 'Oldest pending evidence: {{time}}', {
                  time: oldestPending,
                })
              : t(
                  'game.content.cheat.pending_jobs_detail',
                  'The report may change after durable evaluation catches up.'
                )}
          </StatusAlert>
        )}

        {finalizing && pendingJobs === 0 && !report?.lastError && (
          <StatusAlert
            tone="info"
            title={t('game.content.cheat.finalizing', 'Final reconciliation pending')}
            iconPath={mdiShieldSearch}
          >
            {t(
              'game.content.cheat.finalizing_detail',
              'Competitive evidence is closed while the immutable final detector snapshot completes.'
            )}
          </StatusAlert>
        )}

        {capabilityCounts && (
          <details className={classes.coverage}>
            <summary className={classes.summary}>
              <span className={classes.coverageTitle}>
                {t('game.content.cheat.detector_coverage', 'Detector coverage')}
              </span>
              <span className={classes.counts}>
                <span>
                  {t('game.content.cheat.detectors_active', '{{count}} active', { count: capabilityCounts.active })}
                </span>
                <span>
                  {t('game.content.cheat.detectors_background', '{{count}} background', {
                    count: capabilityCounts.background,
                  })}
                </span>
                <span data-limited={capabilityCounts.telemetryOnly > 0 || undefined}>
                  {t('game.content.cheat.detectors_telemetry', '{{count}} telemetry only', {
                    count: capabilityCounts.telemetryOnly,
                  })}
                </span>
                <span data-limited={capabilityCounts.unimplemented > 0 || undefined}>
                  {t('game.content.cheat.detectors_unavailable', '{{count}} unavailable', {
                    count: capabilityCounts.unimplemented,
                  })}
                </span>
              </span>
              <span className={classes.toggle}>
                <span>{t('game.content.cheat.detector_inventory_toggle', 'View detector inventory')}</span>
                <Icon path={mdiChevronDown} size={0.8} aria-hidden />
              </span>
            </summary>
            <Stack gap="xs" p="sm">
              <Text size="sm" c="var(--app-text-secondary)">
                {t(
                  'game.content.cheat.detector_coverage_note',
                  'Telemetry-only and unavailable rules cannot produce scored evidence in this report.'
                )}
              </Text>
              <TableViewport
                className={classes.inventoryScroll}
                label={t('game.content.cheat.detector_inventory_region', 'Detector inventory')}
              >
                <Table className={classes.inventory}>
                  <Table.Caption>
                    <VisuallyHidden>
                      {t(
                        'game.content.cheat.detector_inventory_caption',
                        'Anti-cheat detector implementation and scoring coverage'
                      )}
                    </VisuallyHidden>
                  </Table.Caption>
                  <Table.Thead>
                    <Table.Tr>
                      <Table.Th scope="col">{t('game.content.cheat.detector_code', 'Detector')}</Table.Th>
                      <Table.Th scope="col">{t('game.content.cheat.detector_status', 'Status')}</Table.Th>
                      <Table.Th scope="col">{t('game.content.cheat.detector_scope', 'Scope')}</Table.Th>
                      <Table.Th scope="col">{t('game.content.cheat.detector_detail', 'Details')}</Table.Th>
                    </Table.Tr>
                  </Table.Thead>
                  <Table.Tbody>
                    {report?.detectorCapabilities?.map((detector) => (
                      <Table.Tr key={detector.code}>
                        <Table.Td>
                          <Text size="xs" ff="monospace">
                            {detector.code}
                          </Text>
                        </Table.Td>
                        <Table.Td>
                          <Badge size="sm" variant="light" color={STATUS_TONES[detectorTones[detector.status]]?.color}>
                            {t(
                              `game.content.cheat.detector_status_value.${detector.status}`,
                              detectorStatusFallback[detector.status]
                            )}
                          </Badge>
                        </Table.Td>
                        <Table.Td>
                          <Text size="xs">
                            {t(
                              `game.content.cheat.detector_scope_value.${detector.scope}`,
                              detectorScopeFallback[detector.scope]
                            )}
                          </Text>
                        </Table.Td>
                        <Table.Td>
                          <Text size="xs" c="dimmed">
                            {detector.detail ?? t('common.label.not_available', 'Not provided')}
                          </Text>
                        </Table.Td>
                      </Table.Tr>
                    ))}
                  </Table.Tbody>
                </Table>
              </TableViewport>
            </Stack>
          </details>
        )}

        <Tabs value={activeTab} onChange={handleTabChange} variant="pills" radius="md" keepMounted={false}>
          <Tabs.List className={classes.tabs} aria-labelledby="cheat-report-title">
            <Tabs.Tab value="analysis" leftSection={<Icon path={mdiChartBox} size={0.8} aria-hidden />}>
              {isMobile
                ? t('game.tab.cheat.analysis_short', 'Analysis')
                : t('game.tab.cheat.analysis', 'Anomaly Analysis')}
            </Tabs.Tab>
            <Tabs.Tab
              ref={incidentTab}
              value="submissions"
              leftSection={<Icon path={mdiFlagVariant} size={0.8} aria-hidden />}
            >
              {t('game.cheat_analysis.incidents', 'Flag incidents')}
            </Tabs.Tab>
            {isAdmin && (
              <Tabs.Tab value="honeypot" leftSection={<Icon path={mdiShieldSearch} size={0.8} aria-hidden />}>
                {t('game.cheat_analysis.honeypot.tab', 'Honeypot Activity')}
              </Tabs.Tab>
            )}
          </Tabs.List>

          <Tabs.Panel value="analysis" pt="sm">
            {isLoading && !report ? (
              <LoadingState variant="page" label={t('game.content.cheat.loading', 'Loading cheat analysis…')} />
            ) : error && !report ? (
              <StatusAlert
                tone="error"
                title={t('game.content.cheat.load_failed', 'Failed to load report')}
                action={
                  <Button size="xs" variant="subtle" onClick={refresh} loading={isValidating}>
                    {t('common.button.retry', 'Retry')}
                  </Button>
                }
              >
                <Text size="sm">{tryGetErrorMsg(error, t)}</Text>
              </StatusAlert>
            ) : (
              <CheatInfo
                report={report || null}
                mutate={mutate}
                canManageParticipations={isAdmin}
                globalSearch={globalSearch}
                setGlobalSearch={setGlobalSearch}
                filters={filters}
                setFilters={setFilters}
                onShowIncidents={openIncidents}
              />
            )}
          </Tabs.Panel>

          {isAdmin && (
            <Tabs.Panel value="honeypot" pt="sm">
              <HoneypotActivity />
            </Tabs.Panel>
          )}

          <Tabs.Panel value="submissions" pt="sm">
            <CheatSubmissionLog
              gameId={numId}
              active={activeTab === 'submissions'}
              teamFilter={teamFilter}
              clearTeam={() => setTeamFilter(null)}
            />
          </Tabs.Panel>
        </Tabs>
      </Stack>
    </WithGameMonitor>
  )
}

export default CheatCheck
