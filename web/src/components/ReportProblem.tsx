import { Button, Checkbox, Group, Stack, Text, Textarea } from '@mantine/core'
import { useState } from 'react'
import { AccessibleModal } from '@Components/AccessibleModal'
import { hasAuthSession } from '@Utils/AuthState'
import { scrubFeedback } from '@Utils/ErrorFeedback'
import { reportBrowserFailure, validErrorReference } from '@Utils/ErrorTelemetry'
import api from '@Api'

export function ReportProblem({ reference }: { reference?: string }) {
  const [opened, setOpened] = useState(false)
  const [capturedReference, setCapturedReference] = useState<string>()
  const [trying, setTrying] = useState('')
  const [expected, setExpected] = useState('')
  const [contact, setContact] = useState(false)
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState('')
  const [creating, setCreating] = useState(false)
  const open = async () => {
    if (creating) return
    setCreating(true)
    setMessage('')
    const selected = validErrorReference(reference) ? reference : await reportBrowserFailure('UserReportedFailure')
    setCreating(false)
    if (!selected) {
      setMessage('Reporting is temporarily unavailable. Try again shortly.')
      return
    }
    setCapturedReference(selected)
    setOpened(true)
  }
  const submit = async () => {
    if (pending || !capturedReference || !trying.trim()) return
    setPending(true)
    setMessage('')
    try {
      await api.errorInbox.feedback({
        reference: capturedReference.slice(4),
        trying: scrubFeedback(trying),
        expected: scrubFeedback(expected),
        contact,
      })
      setMessage('Report sent. Thank you.')
      setTrying('')
      setExpected('')
    } catch {
      setMessage('Could not send the report. Try again shortly.')
    } finally {
      setPending(false)
    }
  }
  return (
    <>
      <Button variant="subtle" loading={creating} onClick={() => void open()}>
        Report this problem
      </Button>
      {!opened && message && (
        <Text size="sm" role="status">
          {message}
        </Text>
      )}
      <AccessibleModal opened={opened} onClose={() => setOpened(false)} title="Report this problem">
        <Stack>
          <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
            Reference: {capturedReference}
          </Text>
          <Text size="sm" c="dimmed">
            Do not paste flags, credentials, challenge solutions, or private source. Your description is shared with
            platform administrators.
          </Text>
          <Textarea
            label="What were you trying to do?"
            value={trying}
            onChange={(e) => setTrying(e.currentTarget.value)}
            maxLength={500}
            required
            autosize
            minRows={2}
          />
          <Textarea
            label="What did you expect?"
            value={expected}
            onChange={(e) => setExpected(e.currentTarget.value)}
            maxLength={500}
            autosize
            minRows={2}
          />
          <Checkbox
            label="Administrators may contact me about this report"
            checked={contact}
            disabled={!hasAuthSession()}
            description={
              !hasAuthSession()
                ? 'Sign in to allow account follow-up. You can send feedback without signing in.'
                : undefined
            }
            onChange={(e) => setContact(e.currentTarget.checked)}
          />
          {message && (
            <Text role="status" size="sm">
              {message}
            </Text>
          )}
          <Group justify="flex-end">
            <Button variant="default" onClick={() => setOpened(false)}>
              Close
            </Button>
            <Button loading={pending} disabled={!trying.trim()} onClick={() => void submit()}>
              Send report
            </Button>
          </Group>
        </Stack>
      </AccessibleModal>
    </>
  )
}
