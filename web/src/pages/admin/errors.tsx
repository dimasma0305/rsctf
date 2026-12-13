import { Badge, Button, Group, Select, Stack, Text, Anchor } from '@mantine/core'
import { useState } from 'react'
import useSWR from 'swr'
import { AccessibleModal } from '@Components/AccessibleModal'
import { Empty } from '@Components/Empty'
import { RequestError } from '@Components/RequestError'
import { AdminPage } from '@Components/admin/AdminPage'
import { LoadingState } from '@Components/ui/LoadingState'
import { SectionCard } from '@Components/ui/SectionCard'
import { ISSUE_STATUSES, type IssueStatus, type ErrorIssue } from '@Utils/ErrorInbox'
import api from '@Api'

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
  const [status, setStatus] = useState<IssueStatus | undefined>()
  const [before, setBefore] = useState<{ before: number; beforeId: string } | undefined>()
  const [selected, setSelected] = useState<ErrorIssue>()
  const { data, error, isLoading, isValidating, mutate } = useSWR(
    ['admin-error-inbox', status, before],
    () => api.errorInbox.list(status, before),
    { revalidateOnFocus: false }
  )
  return (
    <AdminPage
      head={
        <>
          <Select
            label="Status"
            placeholder="All issues"
            clearable
            data={ISSUE_STATUSES}
            value={status ?? null}
            onChange={(value) => {
              setStatus((value as IssueStatus) || undefined)
              setBefore(undefined)
            }}
          />
          <Button variant="default" loading={isValidating} onClick={() => void mutate().catch(() => undefined)}>
            Refresh
          </Button>
        </>
      }
    >
      <Stack>
        <Text size="sm" c="dimmed">
          Application failures and player challenge reports. Counts reflect retained, sampled reports.
          Automatic reports exclude messages, URLs, bodies, and private content.
        </Text>
        {isLoading && <LoadingState label="Loading error inbox" />}
        {error && <RequestError name="error inbox" onRetry={mutate} retrying={isValidating} />}
        {data?.length === 0 && <Empty title="No issues" description="No retained failures match this filter." />}
        {data?.map((issue) => (
          <SectionCard
            key={issue.id}
            title={issueTitle(issue)}
            actions={
              <Button variant="default" onClick={() => setSelected(issue)}>
                View issue
              </Button>
            }
          >
            <Stack gap="xs">
              <Group>
                <Badge variant="light">{issue.status}</Badge>
                <Text size="sm">
                  {issue.occurrences} occurrences · {issue.affectedSessions} sessions
                </Text>
              </Group>
              <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
                {issue.code === 'ChallengeReport' ? issue.location : issue.route || issue.location || 'Background task'}
              </Text>
              <Text size="xs" c="dimmed">
                First: v{issue.firstRelease} · Latest: v{issue.lastRelease} ·{' '}
                {new Date(issue.lastSeen).toLocaleString()}
              </Text>
            </Stack>
          </SectionCard>
        ))}
        <Group justify="space-between">
          <Button variant="default" disabled={before === undefined || isLoading} onClick={() => setBefore(undefined)}>
            Newest issues
          </Button>
          <Button
            variant="default"
            disabled={data?.length !== 50 || isLoading}
            onClick={() => {
              const last = data?.at(-1)
              if (last) setBefore({ before: last.lastSeen, beforeId: last.id })
            }}
          >
            Older issues
          </Button>
        </Group>
      </Stack>
      {selected && (
        <IssueDetails key={selected.id} issue={selected} close={() => setSelected(undefined)} refresh={mutate} />
      )}
    </AdminPage>
  )
}
