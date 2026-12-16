import { Badge, Button, Group, Select, Stack, Text, Anchor, Title } from '@mantine/core'
import { mdiChevronRight, mdiRefresh } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import { AccessibleModal } from '@Components/AccessibleModal'
import { Empty } from '@Components/Empty'
import { RequestError } from '@Components/RequestError'
import { AdminPage } from '@Components/admin/AdminPage'
import { PageFilter } from '@Components/admin/PageFilter'
import { LoadingState } from '@Components/ui/LoadingState'
import { SectionCard } from '@Components/ui/SectionCard'
import { ISSUE_STATUSES, type IssueStatus, type ErrorIssue } from '@Utils/ErrorInbox'
import api from '@Api'
import classes from '@Styles/AdminInbox.module.css'

const statusColors: Record<IssueStatus, string> = {
  New: 'blue',
  Recurring: 'orange',
  Resolved: 'teal',
  Ignored: 'gray',
}

const issueTitle = (issue: ErrorIssue) => {
  if (issue.code === 'ChallengeReport') return 'Player challenge report'
  if (issue.code === 'DockerEgressUnsupported') return 'Docker blocks allowEgress=true for A&D and KotH'
  if (issue.code === 'RuntimeProfileUnavailable') return 'Challenge runtime profile unavailable'
  return `${issue.source}: ${issue.code}`
}

function IssueDetails({
  issue,
  close,
  refresh,
}: {
  issue: ErrorIssue
  close: () => void
  refresh: () => Promise<unknown>
}) {
  const { data, error, mutate, isLoading } = useSWR(
    ['admin-error-detail', issue.id],
    () => api.errorInbox.detail(issue.id),
    // Each explicit open needs current occurrences and participant feedback,
    // even if an administrator closed this issue only a moment ago.
    { revalidateOnFocus: false, dedupingInterval: 0 }
  )
  const [pending, setPending] = useState(false)
  const [failure, setFailure] = useState(false)
  const configuration = issue.source === 'Configuration' ? data?.occurrences[0]?.context : undefined
  const changeStatus = async (status: string | null) => {
    if (!status || pending) return
    setPending(true)
    setFailure(false)
    try {
      await api.errorInbox.update(issue.id, status as IssueStatus)
      await refresh()
      close()
    } catch {
      setFailure(true)
    } finally {
      setPending(false)
    }
  }
  return (
    <AccessibleModal opened onClose={close} title={issueTitle(issue)} size="lg" styles={{ header: { gap: 'var(--mantine-spacing-sm)' } }}>
      <Stack>
        {configuration?.gameId && configuration.challengeId && (
          <Anchor size="sm" href={`/admin/games/${configuration.gameId}/challenges/${configuration.challengeId}`}>
            Open challenge #{configuration.challengeId}
            {issue.code === 'DockerEgressUnsupported' && ' and set ad.allowEgress to false for Docker.'}
          </Anchor>
        )}
        <Select
          label="Issue status"
          data={ISSUE_STATUSES}
          value={issue.status}
          onChange={(value) => void changeStatus(value)}
          disabled={pending}
        />
        {failure && <Text role="alert">Could not update the issue. Try again.</Text>}
        <Text size="sm">
          First appeared in v{issue.firstRelease}. Last seen in v{issue.lastRelease}.
        </Text>
        <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
          {issue.route || 'Background task'} {issue.location}
        </Text>
        {isLoading && <LoadingState />}
        {error && <RequestError name="issue details" onRetry={mutate} />}
        {data && (
          <>
            <SectionCard title="Last 24 hours" order={2} density="sm">
              {data.trend.length ? (
                <Group gap="sm">
                  {data.trend.map((point) => (
                    <Text key={point.hour} size="sm">
                      {new Date(point.hour).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}:{' '}
                      {point.count}
                    </Text>
                  ))}
                </Group>
              ) : (
                <Text size="sm" c="dimmed">
                  No recent occurrences.
                </Text>
              )}
            </SectionCard>
            <SectionCard title="Recent occurrences" order={2} density="sm">
              <Stack gap="sm">
                {data.occurrences.map((occurrence) => (
                  <Stack key={occurrence.id} gap={4}>
                    <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
                      ERR-{occurrence.id}
                    </Text>
                    <Text size="xs" c="dimmed">
                      {new Date(occurrence.seen).toLocaleString()} · v{occurrence.release}
                    </Text>
                    <Text size="xs" style={{ overflowWrap: 'anywhere' }}>
                      Build: {occurrence.gitSha}
                    </Text>
                    {occurrence.context.gameId && (
                      <Anchor size="sm" href={`/admin/games/${occurrence.context.gameId}`}>
                        Open event #{occurrence.context.gameId}
                      </Anchor>
                    )}
                    {occurrence.context.jobId && (
                      <Text size="xs" style={{ overflowWrap: 'anywhere' }}>
                        Job: {occurrence.context.jobId}
                      </Text>
                    )}
                    {occurrence.context.requestId && (
                      <Text size="xs" style={{ overflowWrap: 'anywhere' }}>
                        Request: ERR-{occurrence.context.requestId}
                      </Text>
                    )}
                    {occurrence.context.workerId && (
                      <Anchor size="sm" href="/admin/workers">
                        Worker: {occurrence.context.workerId}
                      </Anchor>
                    )}
                    {occurrence.context.bindingId && (
                      <Anchor size="sm" href="/admin/repo-bindings">
                        Repository binding #{occurrence.context.bindingId}
                      </Anchor>
                    )}
                    {issue.source === 'Build' && (
                      <Anchor size="sm" href="/admin/builds">
                        Open builds
                      </Anchor>
                    )}
                    {occurrence.context.operationId && (
                      <Text size="xs" style={{ overflowWrap: 'anywhere' }}>
                        Operation: {occurrence.context.operationId}
                      </Text>
                    )}
                    {occurrence.context.challengeId && (
                      ['ChallengeAssetUnavailable', 'ChallengeReport'].includes(issue.code) && occurrence.context.gameId ? (
                        <Anchor size="sm" href={`/admin/games/${occurrence.context.gameId}/challenges/${occurrence.context.challengeId}`}>
                          Open challenge #{occurrence.context.challengeId}
                          {issue.code === 'ChallengeAssetUnavailable' && ' to rebuild or reconcile its image'}
                        </Anchor>
                      ) : <Text size="xs">Challenge #{occurrence.context.challengeId}</Text>
                    )}
                    {occurrence.context.lifecyclePhase && <Text size="xs">Phase: {occurrence.context.lifecyclePhase}</Text>}
                    {occurrence.context.browser && (
                      <Text size="xs">
                        {occurrence.context.browser} · {occurrence.context.os}
                      </Text>
                    )}
                    {occurrence.context.documentRelease && (
                      <Text size="xs">
                        {({
                          Previous: 'Page from an older release',
                          Current: 'Page from the current release',
                          Newer: 'Page newer than the reporting server',
                          DifferentBuild: 'Different frontend build',
                          Unknown: 'Page release unknown',
                        })[occurrence.context.documentRelease]}
                      </Text>
                    )}
                    {occurrence.context.assetKind && (
                      <Text size="xs">
                        {occurrence.context.assetKind}
                        {occurrence.context.extensionOrigin ? ' · browser extension'
                          : occurrence.context.sameOrigin === true ? ' · same origin'
                            : occurrence.context.sameOrigin === false ? ' · external' : ''}
                        {occurrence.context.hashedStaticAsset && ' · hashed static asset'}
                      </Text>
                    )}
                    {occurrence.context.documentBeforeRelease != null && (
                      <Text size="xs">
                        {occurrence.context.documentBeforeRelease ? 'Opened before rollout' : 'Opened after rollout'}
                      </Text>
                    )}
                    {occurrence.context.frames?.map((frame, index) => (
                      <Text key={index} size="xs">
                        Stack frame {index + 1}: line {frame.line}, column {frame.column}
                      </Text>
                    ))}
                  </Stack>
                ))}
              </Stack>
            </SectionCard>
            <SectionCard title="Participant feedback" order={2} density="sm">
              {data.feedback.length ? (
                <Stack>
                  {data.feedback.map((feedback) => (
                    <Stack key={feedback.reference} gap={4}>
                      <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
                        {feedback.trying}
                      </Text>
                      <Text size="sm" c="dimmed" style={{ overflowWrap: 'anywhere' }}>
                        {feedback.expected && `Expected: ${feedback.expected}`}
                      </Text>
                      <Text size="xs" style={{ overflowWrap: 'anywhere' }}>
                        ERR-{feedback.reference}
                      </Text>
                      <Text size="xs">
                        {feedback.contactUser
                          ? `Contact permitted · account ${feedback.contactUser}`
                          : 'No permission to contact'}
                      </Text>
                    </Stack>
                  ))}
                </Stack>
              ) : (
                <Text size="sm" c="dimmed">
                  No feedback yet.
                </Text>
              )}
            </SectionCard>
          </>
        )}
      </Stack>
    </AccessibleModal>
  )
}

export default function Errors() {
  const { t } = useTranslation()
  const [search, setSearch] = useState('')
  const [status, setStatus] = useState<IssueStatus | undefined>()
  const [before, setBefore] = useState<{ before: number; beforeId: string } | undefined>()
  const [selected, setSelected] = useState<ErrorIssue>()
  const term = search.trim().toLowerCase()
  const reference = /^(?:err-\s*)?([\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12})$/.exec(term)?.[1]
  const cursor = reference ? undefined : before
  const { data, error, isLoading, isValidating, mutate } = useSWR(
    ['admin-error-inbox', status, cursor, reference],
    () => api.errorInbox.list(status, cursor, reference),
    { revalidateOnFocus: false, keepPreviousData: false }
  )
  const issues = reference ? (data ?? []) : (data ?? []).filter((issue) =>
    [issueTitle(issue), issue.source, issue.code, issue.route, issue.location, issue.firstRelease, issue.lastRelease]
      .some((field) => field.toLowerCase().includes(term))
  )
  return (
    <AdminPage
      headerActions={
        <Button
          variant="default"
          leftSection={<Icon path={mdiRefresh} size={0.8} aria-hidden="true" />}
          loading={isValidating}
          onClick={() => void mutate().catch(() => undefined)}
        >
          {t('admin.operations.refresh')}
        </Button>
      }
      head={
        <PageFilter
          label={t('admin.operations.search_issues')}
          placeholder={t('admin.operations.issue_placeholder')}
          value={search}
          onChange={(value) => {
            setSearch(value)
            if (value.trim().toLowerCase().startsWith('err-')) setBefore(undefined)
          }}
          shown={issues.length}
          total={data?.length}
        >
          <Select
            label={t('common.label.status')}
            placeholder={t('admin.inbox.all')}
            clearable
            data={ISSUE_STATUSES}
            value={status ?? null}
            onChange={(value) => {
              setStatus((value as IssueStatus) || undefined)
              setBefore(undefined)
            }}
          />
        </PageFilter>
      }
    >
      <Stack gap="sm">
        <Text size="sm" c="dimmed">
          {t('admin.inbox.about')}
        </Text>
        {isLoading && <LoadingState label="Loading error inbox" />}
        {error && <RequestError name="error inbox" onRetry={mutate} retrying={isValidating} />}
        {data && !error && !issues.length && (
          <Empty
            title={t('admin.inbox.empty')}
            description={t('admin.inbox.empty_hint')}
            action={(term || status) && (
              <Button
                variant="default"
                onClick={() => {
                  setSearch('')
                  setStatus(undefined)
                  setBefore(undefined)
                }}
              >
                {t('common.workspace.reset_filters')}
              </Button>
            )}
          />
        )}
        {issues.length > 0 && (
          <div className={classes.list}>
            {issues.map((issue) => (
              <article key={issue.id} className={classes.issue} aria-labelledby={`issue-${issue.id}`}>
                <Stack gap={4} miw={0}>
                  <Group gap="xs">
                    <Badge variant="light" color={statusColors[issue.status]}>
                      {issue.status}
                    </Badge>
                    <Title order={2} size="h4" id={`issue-${issue.id}`}>
                      {issueTitle(issue)}
                    </Title>
                  </Group>
                  <Text size="sm" className={classes.location}>
                    {issue.code === 'ChallengeReport' ? issue.location : issue.route || issue.location || 'Background task'}
                  </Text>
                  <Text size="xs" c="dimmed">
                    {t('admin.inbox.versions', { first: issue.firstRelease, last: issue.lastRelease })}
                  </Text>
                </Stack>
                <Stack gap={4} className={classes.frequency}>
                  <Text size="sm" fw={600}>
                    {t('admin.inbox.occurrences', { count: issue.occurrences })} ·{' '}
                    {t('admin.inbox.sessions', { count: issue.affectedSessions })}
                  </Text>
                  <Text size="xs" c="dimmed">
                    {new Date(issue.lastSeen).toLocaleString()}
                  </Text>
                </Stack>
                <Button
                  variant="default"
                  aria-describedby={`issue-${issue.id}`}
                  rightSection={<Icon path={mdiChevronRight} size={0.8} aria-hidden="true" />}
                  onClick={() => setSelected(issue)}
                >
                  {t('admin.inbox.view')}
                </Button>
              </article>
            ))}
          </div>
        )}
        {(before || data?.length === 50) && (
          <Group justify="space-between" gap="xs">
            <Button variant="default" disabled={before === undefined || isLoading} onClick={() => setBefore(undefined)}>
              {t('admin.inbox.newest')}
            </Button>
            <Button
              variant="default"
              disabled={data?.length !== 50 || isLoading}
              onClick={() => {
                const last = data?.at(-1)
                if (last) setBefore({ before: last.lastSeen, beforeId: last.id })
              }}
            >
              {t('admin.inbox.older')}
            </Button>
          </Group>
        )}
      </Stack>
      {selected && (
        <IssueDetails key={selected.id} issue={selected} close={() => setSelected(undefined)} refresh={mutate} />
      )}
    </AdminPage>
  )
}
