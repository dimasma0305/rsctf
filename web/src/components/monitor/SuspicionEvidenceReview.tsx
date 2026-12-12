import { Badge, Box, Button, Card, Group, Stack, Text } from '@mantine/core'
import { useCallback, type FC } from 'react'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import api from '@Api'
import { EvidenceFields } from './EvidenceFields'
import classes from './ReviewDetails.module.css'

interface SuspicionEvidenceReviewProps {
  gameId: number
  eventId: number
}

const ASSESSMENT_META = {
  directEvidence: { color: 'red', label: 'Direct evidence' },
  strongIndicator: { color: 'orange', label: 'Strong indicator' },
  behavioralIndicator: { color: 'yellow', label: 'Behavioral indicator' },
  contextOnly: { color: 'gray', label: 'Context only' },
} as const

const SOURCE_META = {
  verified: { color: 'green', label: 'Verified source' },
  supporting: { color: 'blue', label: 'Supporting records' },
  synthetic: { color: 'violet', label: 'Synthetic demo' },
  unavailable: { color: 'red', label: 'Source unavailable' },
  quarantined: { color: 'gray', label: 'Quarantined legacy event' },
} as const

function displayTime(value?: number | null) {
  return value == null ? '—' : new Date(value).toLocaleString()
}

export const SuspicionEvidenceReviewPanel: FC<SuspicionEvidenceReviewProps> = ({ gameId, eventId }) => {
  const { t } = useTranslation()
  const request = useCallback(
    async (signal: AbortSignal) => (await api.cheatReport.cheatReportEventEvidence(gameId, eventId, { signal })).data,
    [eventId, gameId]
  )
  const { data, error, isLoading, isValidating, mutate } = useChallengePolling({
    key: `/api/game/${gameId}/cheatreport/events/${eventId}#one-shot`,
    active: true,
    refreshInterval: 0,
    revalidateOnFocus: false,
    revalidateOnReconnect: false,
    request,
  })

  if (isLoading && !data) {
    return (
      <LoadingState
        variant="inline"
        showLabel
        label={t('game.cheat_analysis.evidence_loading', 'Loading immutable evidence sources…')}
      />
    )
  }

  if (error || !data) {
    return (
      <StatusAlert
        tone="error"
        title={t('game.cheat_analysis.evidence_load_failed', 'Evidence could not be loaded')}
        action={
          <Button size="xs" variant="subtle" color="red" loading={isValidating} onClick={() => void mutate()}>
            {t('common.action.retry', 'Retry')}
          </Button>
        }
      >
        <Text size="sm">
          {t(
            'game.cheat_analysis.evidence_load_failed_detail',
            'The score row is not enough to support an administrative decision. Retry the source review.'
          )}
        </Text>
      </StatusAlert>
    )
  }

  const assessment = ASSESSMENT_META[data.assessment]
  const source = SOURCE_META[data.sourceStatus]
  const proofVerified = data.isDirectProof && data.sourceStatus === 'verified'
  const downloadReview = () => {
    const url = URL.createObjectURL(new Blob([`${JSON.stringify(data, null, 2)}\n`], { type: 'application/json' }))
    const link = document.createElement('a')
    link.href = url
    link.download = `rsctf-evidence-game-${gameId}-event-${eventId}.json`
    link.click()
    URL.revokeObjectURL(url)
  }

  return (
    <section className={classes.sourceReview} aria-label={t('game.cheat_analysis.evidence_review', 'Evidence review')}>
      <Stack gap="md">
        <div className={classes.sourceHeader}>
          <Box>
            <Group gap="xs">
              <Text fw={700}>{data.detectorCode}</Text>
              <Badge color={assessment.color} variant="light">
                {t(`game.cheat_analysis.assessment.${data.assessment}`, assessment.label)}
              </Badge>
              <Badge color={source.color} variant="outline">
                {t(`game.cheat_analysis.source_status.${data.sourceStatus}`, source.label)}
              </Badge>
            </Group>
            <Text size="sm" mt={4}>
              {data.summary}
            </Text>
          </Box>
          <Stack gap={1} align="flex-start">
            <Text size="xs" c="dimmed">
              {t('game.cheat_analysis.observed_at', 'Observed at')}
            </Text>
            <Text size="xs" ff="monospace">
              {displayTime(data.observedAt)}
            </Text>
            <Button size="xs" variant="default" mt={4} onClick={downloadReview}>
              {t('game.cheat_analysis.download_evidence', 'Download evidence JSON')}
            </Button>
          </Stack>
        </div>

        <StatusAlert
          tone={proofVerified ? 'success' : data.assessment === 'contextOnly' ? 'neutral' : 'warning'}
          title={
            proofVerified
              ? t('game.cheat_analysis.direct_proof_verified', 'Direct source verified')
              : t('game.cheat_analysis.human_review_required', 'Human review required')
          }
        >
          <Text size="sm">{data.explanation}</Text>
        </StatusAlert>

        <div className={classes.sourceMeta}>
          <Box>
            <Text size="xs" c="dimmed">
              {t('game.cheat_analysis.event_id', 'Event ID')}
            </Text>
            <Text size="sm" ff="monospace">
              #{data.eventId}
            </Text>
          </Box>
          <Box>
            <Text size="xs" c="dimmed">
              {t('game.cheat_analysis.evidence_identity', 'Evidence identity')}
            </Text>
            <Text size="sm" ff="monospace" style={{ overflowWrap: 'anywhere' }}>
              {data.evidenceKey}
            </Text>
          </Box>
          <Box>
            <Text size="xs" c="dimmed">
              {t('game.cheat_analysis.frozen_weight', 'Frozen rule weight')}
            </Text>
            <Text size="sm">{data.scoreDelta}</Text>
          </Box>
        </div>

        <Stack gap="xs">
          <Text fw={700} size="sm">
            {t('game.cheat_analysis.source_records', 'Source records')} · {data.sources.length}
          </Text>
          {data.sources.map((record, index) => (
            <Card key={`${record.sourceType}:${record.sourceId ?? index}`} withBorder padding="sm" radius="sm">
              <Stack gap="xs">
                <Group justify="space-between" align="flex-start">
                  <Box>
                    <Group gap="xs">
                      <Text fw={650} size="sm">
                        {record.title}
                      </Text>
                      {record.immutable && (
                        <Badge size="xs" color="teal" variant="light">
                          {t('game.cheat_analysis.immutable', 'Immutable')}
                        </Badge>
                      )}
                    </Group>
                    {record.sourceId && (
                      <Text size="xs" c="dimmed" ff="monospace" style={{ overflowWrap: 'anywhere' }}>
                        {record.sourceId}
                      </Text>
                    )}
                  </Box>
                  <Text size="xs" c="dimmed" ff="monospace">
                    {displayTime(record.recordedAt)}
                  </Text>
                </Group>
                <Text size="sm" c="dimmed">
                  {record.summary}
                </Text>
                {record.facts.length > 0 && <EvidenceFields fields={record.facts} limit={6} />}
              </Stack>
            </Card>
          ))}
        </Stack>

        <div className={classes.guidance}>
          <Box>
            <Text fw={700} size="sm">
              {t('game.cheat_analysis.limitations', 'Limitations')}
            </Text>
            <Box component="ul" m={0} pl="lg">
              {data.limitations.map((item, index) => (
                <Text component="li" size="xs" c="dimmed" key={index}>
                  {item}
                </Text>
              ))}
            </Box>
          </Box>
          <Box>
            <Text fw={700} size="sm">
              {t('game.cheat_analysis.review_guidance', 'Admin review checklist')}
            </Text>
            <Box component="ul" m={0} pl="lg">
              {data.reviewGuidance.map((item, index) => (
                <Text component="li" size="xs" key={index}>
                  {item}
                </Text>
              ))}
            </Box>
          </Box>
        </div>
      </Stack>
    </section>
  )
}
