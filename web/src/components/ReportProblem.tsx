import { Button, Checkbox, Group, Stack, Text, Textarea } from '@mantine/core'
import { reportTextLimit, saveReports, useChallengeWorkspace, type ReportDraft } from '@Components/competition/ChallengeWorkspace'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal } from '@Components/AccessibleModal'
import { ErrorReference } from '@Components/ui/ErrorReference'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { hasAuthSession } from '@Utils/AuthState'
import { scrubFeedback } from '@Utils/ErrorFeedback'
import { validErrorReference } from '@Utils/ErrorTelemetry'
import { createUuid } from '@Utils/Uuid'
import api from '@Api'

type ReportTarget =
  | { reference: string; challenge?: never; onEdit?: (editing: boolean) => void }
  | {
      challenge: { gameId: number; challengeId: number; title: string; onClose: () => void }
      reference?: never
      onEdit?: never
    }

export function ReportProblem({ reference, challenge, onEdit }: ReportTarget) {
  const { t } = useTranslation()
  const title = challenge
    ? t('challenge.report.title', 'Report challenge')
    : t('common.error_report.details', 'Add more details')
  const sent = t('common.error_report.sent', 'Details added. Thank you.')
  const workspace = useChallengeWorkspace()
  const reports = workspace?.reports
  const key = challenge && `${challenge.gameId}:${challenge.challengeId}`
  const [draft, setDraft] = useState<ReportDraft>(() =>
    (key && reports?.get(key)) || { trying: '', expected: '', contact: false })
  const { trying, expected, contact } = draft
  const [receipt, setReceipt] = useState('')
  const [opened, setOpened] = useState(!!challenge)
  const form = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!opened) return
    let frame = 0
    const revealEditor = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => {
        const field = document.activeElement
        if (field instanceof HTMLTextAreaElement && form.current?.contains(field)) {
          field.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' })
        }
      })
    }
    window.addEventListener('resize', revealEditor)
    window.visualViewport?.addEventListener('resize', revealEditor)
    return () => {
      cancelAnimationFrame(frame)
      window.removeEventListener('resize', revealEditor)
      window.visualViewport?.removeEventListener('resize', revealEditor)
    }
  }, [opened])
  useEffect(() => {
    if (!opened || !onEdit) return
    onEdit(true)
    return () => onEdit(false)
  }, [opened, onEdit])
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState('')
  const confirmation = useRef<HTMLParagraphElement>(null)
  useEffect(() => {
    if (receipt) confirmation.current?.focus()
  }, [receipt])
  if (!challenge && !validErrorReference(reference)) return null
  const close = () => setOpened(false)
  const counter = (value: string) => (
    <Text span inherit>
      {value.length} / {reportTextLimit}
      <Text span inherit fw={600} aria-live="polite">
        {value.length >= reportTextLimit && ` · ${t('challenge.report.limit', 'Limit reached')}`}
      </Text>
    </Text>
  )
  const edit = (change: Partial<ReportDraft>) => {
    const next = { ...draft, operation: undefined, ...change }
    if (key && reports) {
      reports.delete(key)
      if (next.trying || next.expected || next.contact) reports.set(key, next)
      saveReports(workspace)
    }
    setDraft(next)
    setMessage('')
  }
  const submit = async () => {
    if (pending || !trying.trim()) return
    setPending(true)
    setMessage('')
    try {
      const details = {
        trying: scrubFeedback(trying),
        expected: scrubFeedback(expected),
        contact: contact && hasAuthSession(),
      }
      if (challenge) {
        const operation = draft.operation ?? createUuid()
        edit({ operation })
        const id = await api.errorInbox.reportChallenge(challenge.gameId, challenge.challengeId, {
          ...details,
          operationId: operation,
        })
        setReceipt(id)
        if (key && workspace && reports?.get(key)?.operation === operation) {
          reports.delete(key)
          saveReports(workspace)
        }
      } else {
        await api.errorInbox.feedback({ ...details, reference: reference.slice(4) })
        setReceipt(reference)
      }
      setDraft({ trying: '', expected: '', contact: false })
    } catch {
      setMessage(
        challenge
          ? t('challenge.report.failure', 'Could not send the report. Try again shortly.')
          : t('common.error_report.failure', 'Could not add details. Try again shortly.')
      )
    } finally {
      setPending(false)
    }
  }
  return (
    <>
      {!challenge && <Button
        variant="subtle"
        aria-haspopup="dialog"
        aria-expanded={opened}
        data-feedback-open={opened || undefined}
        onClick={() => {
          setMessage('')
          setReceipt('')
          setOpened(true)
        }}
      >
        {title}
      </Button>}
      {!challenge && !opened && (message || receipt) && (
        <Text size="sm" role="status" style={{ overflowWrap: 'anywhere' }}>
          {message || sent}
        </Text>
      )}
      {/* Keep the parent inert until this dialog finishes closing. After rotation
          its Escape listener may run after the report's listener. */}
      <AccessibleModal opened={opened} onClose={close} onExitTransitionEnd={challenge?.onClose}
        returnFocus={!challenge} title={title} zIndex="var(--app-z-feedback)">
        <Stack ref={form} gap="xs">
          {challenge ? (
            <Text size="sm" fw={500} style={{ overflowWrap: 'anywhere' }}>
              {challenge.title}
            </Text>
          ) : (
            <ErrorReference value={reference} />
          )}
          {receipt ? (
            <StatusAlert tone="success">
              <Text ref={confirmation} tabIndex={-1} size="sm">
                {challenge
                  ? t('challenge.report.success', 'Report sent to administrators. Keep this reference for follow-up.')
                  : sent}
              </Text>
              {challenge && <ErrorReference value={receipt} />}
            </StatusAlert>
          ) : (
            <>
              <Text size="sm" c="dimmed">
                {t(
                  'challenge.report.privacy',
                  'Administrators will see your description. Leave out flags, credentials, solutions and private code.'
                )}
              </Text>
              <Textarea
                data-autofocus
                disabled={pending}
                label={
                  challenge
                    ? t('challenge.report.problem', 'What went wrong?')
                    : t('common.error_report.trying', 'What were you trying to do?')
                }
                value={trying}
                onChange={(e) => edit({ trying: e.currentTarget.value })}
                maxLength={reportTextLimit}
                description={counter(trying)}
                inputWrapperOrder={['label', 'input', 'description', 'error']}
                required
                autosize
                minRows={2}
                maxRows={4}
              />
              <Textarea
                disabled={pending}
                label={t('challenge.report.expected', 'What did you expect?')}
                value={expected}
                onChange={(e) => edit({ expected: e.currentTarget.value })}
                maxLength={reportTextLimit}
                description={counter(expected)}
                inputWrapperOrder={['label', 'input', 'description', 'error']}
                autosize
                minRows={2}
                maxRows={4}
              />
              <Checkbox
                label={t('challenge.report.contact', 'Administrators may contact me about this report')}
                checked={contact}
                disabled={pending || !hasAuthSession()}
                description={
                  !hasAuthSession()
                    ? t(
                        'common.error_report.anonymous',
                        'Sign in to allow account follow-up. You can send feedback without signing in.'
                      )
                    : undefined
                }
                onChange={(e) => edit({ contact: e.currentTarget.checked })}
              />
              {message && <StatusAlert tone="error">{message}</StatusAlert>}
            </>
          )}
          <Group justify="flex-end" className="app-dialog-actions">
            <Button variant="default" onClick={close}>
              {t('common.button.close', 'Close')}
            </Button>
            {!receipt && (
              <Button loading={pending} disabled={!trying.trim()} onClick={() => void submit()}>
                {challenge ? t('challenge.report.send', 'Send report') : t('common.error_report.send', 'Send details')}
              </Button>
            )}
          </Group>
        </Stack>
      </AccessibleModal>
    </>
  )
}
