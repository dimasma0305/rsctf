import { Button, Checkbox, Group, Stack, Text, Textarea } from '@mantine/core'
import { mdiAlertCircleOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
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
      challenge: { gameId: number; challengeId: number; title: string; onOpenChange: (opened: boolean) => void }
      reference?: never
      onEdit?: never
    }

export function ReportProblem({ reference, challenge, onEdit }: ReportTarget) {
  const { t } = useTranslation()
  const title = challenge
    ? t('challenge.report.title', 'Report challenge')
    : t('common.error_report.details', 'Add more details')
  const sent = t('common.error_report.sent', 'Details added. Thank you.')
  const operation = useRef<string | undefined>(undefined)
  const [receipt, setReceipt] = useState('')
  const [opened, setOpened] = useState(false)
  const onOpenChange = challenge?.onOpenChange ?? onEdit
  useEffect(() => {
    if (!opened || !onOpenChange) return
    onOpenChange(true)
    return () => onOpenChange(false)
  }, [opened, onOpenChange])
  const [trying, setTrying] = useState('')
  const [expected, setExpected] = useState('')
  const [contact, setContact] = useState(false)
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState('')
  const confirmation = useRef<HTMLParagraphElement>(null)
  useEffect(() => {
    if (receipt) confirmation.current?.focus()
  }, [receipt])
  if (!challenge && !validErrorReference(reference)) return null
  const close = () => setOpened(false)
  const edit = () => {
    operation.current = undefined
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
        operation.current ??= createUuid()
        const id = await api.errorInbox.reportChallenge(challenge.gameId, challenge.challengeId, {
          ...details,
          operationId: operation.current,
        })
        setReceipt(id)
        operation.current = undefined
      } else {
        await api.errorInbox.feedback({ ...details, reference: reference.slice(4) })
        setReceipt(reference)
      }
      setContact(false)
      setTrying('')
      setExpected('')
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
      <Button
        variant="subtle"
        aria-haspopup="dialog"
        aria-expanded={opened}
        data-feedback-open={opened || undefined}
        size={challenge ? 'xs' : undefined}
        leftSection={challenge && <Icon path={mdiAlertCircleOutline} size={0.75} aria-hidden="true" />}
        onClick={() => {
          setMessage('')
          setReceipt('')
          setOpened(true)
        }}
      >
        {title}
      </Button>
      {!opened && (message || receipt) && (
        <Text size="sm" role="status" style={{ overflowWrap: 'anywhere' }}>
          {message || (challenge ? receipt : sent)}
        </Text>
      )}
      <AccessibleModal opened={opened} onClose={close} title={title} zIndex="var(--app-z-feedback)">
        <Stack gap="xs">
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
                onChange={(e) => {
                  edit()
                  setTrying(e.currentTarget.value)
                }}
                maxLength={500}
                required
                autosize
                minRows={2}
                maxRows={4}
              />
              <Textarea
                disabled={pending}
                label={t('challenge.report.expected', 'What did you expect?')}
                value={expected}
                onChange={(e) => {
                  edit()
                  setExpected(e.currentTarget.value)
                }}
                maxLength={500}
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
                onChange={(e) => {
                  edit()
                  setContact(e.currentTarget.checked)
                }}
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
