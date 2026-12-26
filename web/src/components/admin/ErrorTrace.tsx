import { Anchor, Badge, Button, CopyButton, Group, Stack, Text } from '@mantine/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ErrorReference } from '@Components/ui/ErrorReference'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { SectionCard } from '@Components/ui/SectionCard'
import { diagnosticText, resolveSiteCommand, type ErrorIssue, type ErrorOccurrence, type TraceFrame } from '@Utils/ErrorInbox'
import classes from '@Styles/AdminInbox.module.css'

interface Props {
  issue: ErrorIssue
  occurrences: ErrorOccurrence[]
  exact: boolean
}

function BrowserFrames({ frames = [] }: { frames?: TraceFrame[] }) {
  const { t } = useTranslation()
  const first = frames.findIndex((frame) => frame.source)
  const owner = frames.findIndex((frame) => frame.source?.component)
  const row = ({ line, column, source }: TraceFrame, index: number) => (
    <Stack gap={2} key={index} className={classes.frame}>
      <Text size="xs" c="dimmed">
        {t('admin.inbox.compiled_frame', { number: index + 1, line, column })}
      </Text>
      {source?.component && (
        <Text size="sm" fw={600}>{t('admin.inbox.component', { name: source.component })}</Text>
      )}
      {source && (
        <Text component="code" size="sm" ff="monospace" dir="ltr">
          {source.file}:{source.line}:{source.column}
        </Text>
      )}
    </Stack>
  )
  return (
    <Stack gap="xs" className={classes.uiTrace}>
      <Text size="sm" fw={600}>{t('admin.inbox.ui_source')}</Text>
      {first >= 0 ? row(frames[first], first) : (
        <Text size="sm" c="dimmed">{t('admin.inbox.unmapped')}</Text>
      )}
      {owner > first && row(frames[owner], owner)}
      {frames.length > (first >= 0 ? 1 : 0) && (
        <details>
          <summary>{t('admin.inbox.browser_frames', { count: frames.length })}</summary>
          {frames.map(row)}
        </details>
      )}
    </Stack>
  )
}

function BrowserDetails({ context }: { context: ErrorOccurrence['context'] }) {
  return (
    <>
      {context.browser && <Text size="sm">{[context.browser, context.os].filter(Boolean).join(' · ')}</Text>}
      {context.documentRelease && (
        <Text size="sm">
          {
            {
              Previous: 'Page from an older release',
              Current: 'Page from the current release',
              Newer: 'Page newer than the reporting server',
              DifferentBuild: 'Different frontend build',
              Unknown: 'Page release unknown',
            }[context.documentRelease]
          }
        </Text>
      )}
      {context.assetKind && (
        <Text size="sm">
          {context.assetKind}
          {context.extensionOrigin
            ? ' · browser extension'
            : context.sameOrigin === true
              ? ' · same origin'
              : context.sameOrigin === false
                ? ' · external'
                : ''}
          {context.hashedStaticAsset && ' · hashed static asset'}
        </Text>
      )}
      {context.documentBeforeRelease != null && (
        <Text size="sm">{context.documentBeforeRelease ? 'Opened before rollout' : 'Opened after rollout'}</Text>
      )}
    </>
  )
}

export function ErrorTrace({ issue, occurrences, exact }: Props) {
  const { t } = useTranslation()
  const [page, setPage] = useState(1)
  const index = Math.min(page, occurrences.length) - 1
  const entry = occurrences[index]
  if (!entry)
    return (
      <Text size="sm" c="dimmed">
        {t('admin.inbox.no_trace')}
      </Text>
    )
  const { trace, context } = entry
  const resolver = resolveSiteCommand(entry)
  const showUiTrace =
    issue.source === 'Browser' &&
    (Boolean(context.frames?.length) ||
      ['ReactFailure', 'ScriptFailure', 'RuntimeScriptFailure', 'UnhandledRejection'].includes(issue.code))
  return (
    <SectionCard
      title={t(exact ? 'admin.inbox.matching_trace' : 'admin.inbox.trace')}
      density="sm"
      className={classes.trace}
      actions={
        <CopyButton key={entry.id} value={diagnosticText(issue, entry)}>
          {({ copied, copy }) => (
            <Button variant="default" size="xs" onClick={copy}>
              {t(copied ? 'admin.inbox.copied' : 'admin.inbox.copy_trace')}
            </Button>
          )}
        </CopyButton>
      }
    >
      {occurrences.length > 1 && (
        <ResultPagination
          label={t('admin.inbox.browse_trace')}
          total={occurrences.length}
          value={index + 1}
          onChange={setPage}
        />
      )}
      <Stack gap="xs">
        <Text size="sm" c="dimmed" aria-live="polite">
          {new Date(entry.seen).toISOString()} · v{entry.release}
        </Text>
        <ErrorReference value={`ERR-${entry.id}`} />
        {showUiTrace && <BrowserFrames key={entry.id} frames={context.frames} />}
        {trace && (
          <Group gap="xs">
            {trace.httpStatus && (
              <Badge color="red" variant="light">
                {trace.method} {trace.httpStatus}
              </Badge>
            )}
            {trace.jobKind && (
              <Text size="sm" fw={600}>
                {trace.jobKind}
              </Text>
            )}
            {trace.elapsedMs != null && <Text size="sm">{trace.elapsedMs.toLocaleString()} ms</Text>}
            {trace.retryAfterSeconds != null && (
              <Text size="sm">{t('admin.inbox.retry_after', { seconds: trace.retryAfterSeconds })}</Text>
            )}
          </Group>
        )}
        {trace?.cause && (
          <Text size="sm">
            <Text span fw={600}>
              {trace.cause}
            </Text>{' '}
            · {t(`admin.inbox.causes.${trace.cause}`)}
          </Text>
        )}
        <Stack gap={4} className={classes.traceFields}>
          {context.lifecyclePhase && <Text size="sm">Phase: {context.lifecyclePhase}</Text>}
          {trace?.serviceId != null && <Text size="sm">{t('admin.inbox.service', { id: trace.serviceId })}</Text>}
          {trace?.revision != null && <Text size="sm">{t('admin.inbox.revision', { id: trace.revision })}</Text>}
          {context.gameId && (
            <Anchor size="sm" href={`/admin/games/${context.gameId}`}>
              Open event #{context.gameId}
            </Anchor>
          )}
          {context.challengeId &&
            (context.gameId ? (
              <Anchor size="sm" href={`/admin/games/${context.gameId}/challenges/${context.challengeId}`}>
                {['ChallengeAssetUnavailable', 'ChallengeReport'].includes(issue.code) ? 'Open challenge' : 'Challenge'}{' '}
                #{context.challengeId}
                {issue.code === 'ChallengeAssetUnavailable' && ' to rebuild or reconcile its image'}
              </Anchor>
            ) : (
              <Text size="sm">Challenge #{context.challengeId}</Text>
            ))}
          {context.workerId && (
            <Anchor size="sm" href="/admin/workers">
              Worker: {context.workerId}
            </Anchor>
          )}
          {context.bindingId && (
            <Anchor size="sm" href="/admin/repo-bindings">
              Repository binding #{context.bindingId}
            </Anchor>
          )}
          {issue.source === 'Build' && (
            <Anchor size="sm" href="/admin/builds">
              Open builds
            </Anchor>
          )}
          {context.requestId && context.requestId !== entry.id && (
            <Text size="xs">Request: ERR-{context.requestId}</Text>
          )}
          {context.operationId && <Text size="xs">Operation: {context.operationId}</Text>}
          {context.jobId && <Text size="xs">Job: {context.jobId}</Text>}
          <Text size="xs">Build: {entry.gitSha}</Text>
          {trace?.site && <Text size="xs">{t('admin.inbox.site', { site: trace.site })}</Text>}
        </Stack>
        {resolver && (
          <Stack gap={4}>
            <Text size="xs" c="dimmed">
              {t('admin.inbox.resolve_site')}
            </Text>
            <Text component="code" size="xs" className={classes.command}>
              {resolver}
            </Text>
          </Stack>
        )}
        <BrowserDetails context={context} />
      </Stack>
    </SectionCard>
  )
}
