import { Badge, Button, Card, Group, Select, Stack, Text, Textarea } from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { Metric } from '@Components/ui/Metric'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { tryGetErrorMsg } from '@Utils/Shared'
import api, { AntiCheatFindingRow, EvidenceFamily, FindingReviewStatus, FusedEvidenceBreakdown } from '@Api'
import { EvidenceFields } from './EvidenceFields'
import classes from './ReviewDetails.module.css'
import { signalLabel } from './reviewQueue'

const familyLabels: Record<EvidenceFamily, string> = {
  identityCorrelation: 'Identity correlation',
  networkSession: 'Network session',
  timingCadence: 'Timing and cadence',
  trajectorySimilarity: 'Solve trajectory',
  crossTeamPossession: 'Cross-team possession',
  trustedProvenance: 'Trusted provenance',
}

const reviewOptions: Array<{ value: FindingReviewStatus; label: string }> = [
  { value: 'explained', label: 'Explained' },
  { value: 'suspicious', label: 'Suspicious' },
  { value: 'confirmed', label: 'Confirmed' },
  { value: 'dismissed', label: 'Dismissed' },
  { value: 'needsMoreEvidence', label: 'Needs more evidence' },
]

const reviewLabels = reviewOptions.map(({ label }) => label)
const tierLabels = ['Context / 0 points', 'Behavioral', 'Strong', 'Hard']
const REVIEW_NOTE_LIMIT = 4_000

export const truncateReviewNote = (value: string) => Array.from(value).slice(0, REVIEW_NOTE_LIMIT).join('')

export function FusedEvidencePanel({ gameId, participationId }: { gameId: number; participationId: number }) {
  const { t } = useTranslation()
  const [result, setResult] = useState<FusedEvidenceBreakdown | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [activeFinding, setActiveFinding] = useState<number | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [status, setStatus] = useState<FindingReviewStatus>('needsMoreEvidence')
  const [note, setNote] = useState('')
  const [saving, setSaving] = useState(false)
  const identity = `${gameId}:${participationId}`
  const identityRef = useRef(identity)
  const loadGeneration = useRef(0)
  const loadAbort = useRef<AbortController | null>(null)
  const savingRef = useRef(false)
  const activeFindingRef = useRef<number | null>(null)

  const reload = useCallback(async () => {
    const requestIdentity = `${gameId}:${participationId}`
    const generation = ++loadGeneration.current
    loadAbort.current?.abort()
    const controller = new AbortController()
    loadAbort.current = controller
    setLoading(true)
    setError(null)
    try {
      const response = await api.eventSecurity.fusedBreakdown(gameId, participationId, { signal: controller.signal })
      if (identityRef.current !== requestIdentity || loadGeneration.current !== generation) return
      setResult(response.data)
    } catch (requestError) {
      if (controller.signal.aborted || identityRef.current !== requestIdentity || loadGeneration.current !== generation)
        return
      setError(tryGetErrorMsg(requestError, t))
    } finally {
      if (identityRef.current === requestIdentity && loadGeneration.current === generation) setLoading(false)
    }
  }, [gameId, participationId, t])

  useEffect(() => {
    identityRef.current = identity
    loadGeneration.current += 1
    loadAbort.current?.abort()
    setResult(null)
    setSaveError(null)
    setError(null)
    setActiveFinding(null)
    activeFindingRef.current = null
    setStatus('needsMoreEvidence')
    setNote('')
    savingRef.current = false
    setSaving(false)
    void reload()
    return () => {
      loadGeneration.current += 1
      loadAbort.current?.abort()
    }
  }, [identity, reload])

  const relationships = useMemo(() => {
    const counts = new Map<number, number>()
    for (const relation of result?.relationships || []) {
      counts.set(relation.findingId, (counts.get(relation.findingId) || 0) + 1)
    }
    return counts
  }, [result?.relationships])

  const saveReview = async (finding: AntiCheatFindingRow) => {
    if (savingRef.current || activeFinding !== finding.id) return
    const reviewIdentity = `${identity}:${finding.id}`
    savingRef.current = true
    setSaveError(null)
    setSaving(true)
    try {
      await api.eventSecurity.reviewFinding(gameId, finding.id, { status, note: note.trim() || null })
      if (`${identityRef.current}:${activeFindingRef.current}` !== reviewIdentity) return
      showNotification({ color: 'teal', message: t('game.cheat_analysis.review_saved', 'Evidence review recorded') })
      setActiveFinding(null)
      activeFindingRef.current = null
      setStatus('needsMoreEvidence')
      setNote('')
      await reload()
    } catch (requestError) {
      if (`${identityRef.current}:${activeFindingRef.current}` === reviewIdentity)
        setSaveError(tryGetErrorMsg(requestError, t))
    } finally {
      savingRef.current = false
      if (identityRef.current === identity) setSaving(false)
    }
  }

  if (loading && !result) {
    return <LoadingState variant="inline" showLabel label="Loading fused evidence…" />
  }

  return (
    <Stack gap="sm" className={classes.findings}>
      <Group justify="space-between" align="center">
        <div>
          <Text fw={700}>{t('game.cheat_analysis.families', 'Evidence families')}</Text>
          <Text size="xs" c="dimmed">
            {t(
              'game.cheat_analysis.family_note',
              'Review related signals together. A combined score cannot establish certainty.'
            )}
          </Text>
        </div>
        <Button variant="default" size="xs" loading={loading} disabled={saving} onClick={() => void reload()}>
          {error ? t('common.button.retry', 'Retry') : t('game.content.cheat.refresh', 'Refresh')}
        </Button>
      </Group>
      {error && <StatusAlert tone="error">{error}</StatusAlert>}
      {result && (
        <>
          <Group gap="xs" className={classes.summary}>
            <Badge
              variant="light"
              color={result.band === 'evidenced' ? 'alert' : result.band === 'investigate' ? 'orange' : 'gray'}
            >
              {result.bandLabel}
            </Badge>
            <Text size="sm" fw={600}>
              {t('game.cheat_analysis.fused_score', 'Combined score {{score}}', { score: result.total })}
            </Text>
            <Text size="sm">
              {t('game.cheat_analysis.family_count', 'Actionable families {{count}}', {
                count: result.independentActionableFamilies,
              })}
            </Text>
            <Badge color={result.reviewerConfirmed ? 'teal' : 'gray'} variant="light">
              {result.reviewerConfirmed ? 'Reviewer confirmed' : 'Not reviewer confirmed'}
            </Badge>
          </Group>
          <div className={classes.families}>
            {result.families.map((family) => (
              <div key={family.family} className={classes.family}>
                <Text size="sm" fw={600}>
                  {familyLabels[family.family]}
                </Text>
                <Metric label={t('game.cheat_analysis.band.context', 'Context')} value={family.contextCount} />
                <Metric label={t('game.cheat_analysis.tier.behavioral', 'Behavioral')} value={family.behavioral} />
                <Metric label={t('game.cheat_analysis.tier.strong', 'Strong')} value={family.strong} />
                <Metric label={t('game.cheat_analysis.tier.hard', 'Hard')} value={family.hard} />
              </div>
            ))}
          </div>
          {result.findings.map((finding) => (
            <Card key={finding.id} withBorder padding="sm">
              <Stack gap="xs">
                <Group justify="space-between" align="flex-start">
                  <div>
                    <Group gap="xs">
                      <Text size="sm" fw={700}>
                        {signalLabel(finding.detectorCode)}{' '}
                        <Text span size="xs" c="dimmed" ff="monospace">
                          #{finding.id}
                        </Text>
                      </Text>
                      <Badge size="xs" variant="light">
                        {tierLabels[finding.evidenceTier] || 'Unknown tier'}
                      </Badge>
                      {finding.shadow && (
                        <Badge size="xs" color="gray">
                          shadow / no score
                        </Badge>
                      )}
                      {finding.latestReviewStatus != null && (
                        <Badge size="xs" color="blue" variant="light">
                          {reviewLabels[finding.latestReviewStatus] || 'Reviewed'}
                        </Badge>
                      )}
                    </Group>
                    <Text size="xs" c="dimmed">
                      {new Date(finding.occurredAtUtc).toLocaleString()} · {relationships.get(finding.id) || 0} evidence
                      links
                    </Text>
                  </div>
                  <Button
                    size="xs"
                    variant="default"
                    aria-expanded={activeFinding === finding.id}
                    aria-label={`${activeFinding === finding.id ? t('common.button.cancel', 'Cancel') : t('game.cheat_analysis.review', 'Review')} #${finding.id}`}
                    disabled={saving || loading || (activeFinding !== null && activeFinding !== finding.id)}
                    onClick={() => {
                      const opening = activeFinding !== finding.id
                      const nextFinding = opening ? finding.id : null
                      activeFindingRef.current = nextFinding
                      setActiveFinding(nextFinding)
                      setStatus('needsMoreEvidence')
                      setNote('')
                      setSaveError(null)
                    }}
                  >
                    {activeFinding === finding.id
                      ? t('common.button.cancel', 'Cancel')
                      : t('game.cheat_analysis.review', 'Review')}
                  </Button>
                </Group>
                <EvidenceFields
                  fields={Object.entries(finding.details).map(([label, value]) => ({
                    label: signalLabel(label),
                    value: typeof value === 'string' ? value : JSON.stringify(value),
                  }))}
                />
                {activeFinding === finding.id && (
                  <Stack gap="xs" className={classes.reviewForm}>
                    <Select
                      label={t('game.cheat_analysis.disposition', 'Disposition')}
                      disabled={saving}
                      allowDeselect={false}
                      data={reviewOptions}
                      value={status}
                      onChange={(value) => value && setStatus(value as FindingReviewStatus)}
                    />
                    <Textarea
                      label={t('game.cheat_analysis.reviewer_note', 'Reviewer note')}
                      disabled={saving}
                      value={note}
                      description={`${Array.from(note).length} / ${REVIEW_NOTE_LIMIT}`}
                      onChange={(event) => setNote(truncateReviewNote(event.currentTarget.value))}
                    />
                    {saveError && <StatusAlert tone="error">{saveError}</StatusAlert>}
                    <Button
                      size="xs"
                      loading={saving}
                      disabled={saving || loading}
                      onClick={() => void saveReview(finding)}
                    >
                      {t('game.cheat_analysis.record_review', 'Record review')}
                    </Button>
                  </Stack>
                )}
              </Stack>
            </Card>
          ))}
          {!result.findings.length && (
            <Text size="sm" c="dimmed">
              {t('game.cheat_analysis.no_findings', 'No related findings were recorded for this participation.')}
            </Text>
          )}
        </>
      )}
    </Stack>
  )
}
