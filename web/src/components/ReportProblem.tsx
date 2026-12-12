import { Button, Checkbox, Group, Stack, Text, Textarea } from '@mantine/core'
import { mdiAlertCircleOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal } from '@Components/AccessibleModal'
import { hasAuthSession } from '@Utils/AuthState'
import { scrubFeedback } from '@Utils/ErrorFeedback'
import { validErrorReference } from '@Utils/ErrorTelemetry'
import { createUuid } from '@Utils/Uuid'
import api from '@Api'

type ReportTarget =
  | { reference: string; challenge?: never }
  | {
      challenge: { gameId: number; challengeId: number; title: string; onOpenChange: (opened: boolean) => void }
      reference?: never
    }

export function ReportProblem({ reference, challenge }: ReportTarget) {
  const { t } = useTranslation()
  const title = challenge ? t('challenge.report.title', 'Report challenge') : 'Add more details'
  const operation = useRef<string | undefined>(undefined)
  const [receipt, setReceipt] = useState('')
  const [opened, setOpened] = useState(false)
  const onOpenChange = challenge?.onOpenChange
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
        setMessage('Details added. Thank you.')
      }
      setContact(false)
      setTrying('')
      setExpected('')
    } catch {
      setMessage(
        challenge
          ? t('challenge.report.failure', 'Could not send the report. Try again shortly.')
          : 'Could not add details. Try again shortly.'
      )
    } finally {
      setPending(false)
    }
  }
  return (
    <>
      <Button
        variant="subtle"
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
          {receipt || message}
        </Text>
      )}
      <AccessibleModal opened={opened} onClose={close} title={title}>
        <Stack>
          <Text size="sm" fw={500} style={{ overflowWrap: 'anywhere' }}>
            {challenge ? challenge.title : `Reference: ${reference}`}
          </Text>
          {receipt ? (
            <Text ref={confirmation} tabIndex={-1} role="status" size="sm" style={{ overflowWrap: 'anywhere' }}>
              {t('challenge.report.success', 'Report sent to administrators. Keep this reference for follow-up.')}{' '}
              {receipt}
            </Text>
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
                label={challenge ? t('challenge.report.problem', 'What went wrong?') : 'What were you trying to do?'}
                value={trying}
                onChange={(e) => {
                  edit()
                  setTrying(e.currentTarget.value)
                }}
                maxLength={500}
                required
                autosize
                minRows={2}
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
              />
              <Checkbox
                label={t('challenge.report.contact', 'Administrators may contact me about this report')}
                checked={contact}
                disabled={pending || !hasAuthSession()}
                description={
                  !hasAuthSession()
                    ? 'Sign in to allow account follow-up. You can send feedback without signing in.'
                    : undefined
                }
                onChange={(e) => {
                  edit()
                  setContact(e.currentTarget.checked)
                }}
              />
              {message && (
                <Text role="status" size="sm">
                  {message}
                </Text>
              )}
            </>
          )}
          <Group justify="flex-end">
            <Button variant="default" onClick={close}>
              {t('common.button.close', 'Close')}
            </Button>
            {!receipt && (
              <Button loading={pending} disabled={!trying.trim()} onClick={() => void submit()}>
                {challenge ? t('challenge.report.send', 'Send report') : 'Send details'}
              </Button>
            )}
          </Group>
        </Stack>
      </AccessibleModal>
    </>
  )
}
