import { Button, Text, Stack } from '@mantine/core'
import { showNotification, hideNotification } from '@mantine/notifications'
import { useEffect, useState, useSyncExternalStore } from 'react'
import { ReportProblem } from '@Components/ReportProblem'
import { currentError, subscribeErrors, type ErrorNotice } from '@Utils/ErrorTelemetry'

function NoticeContent({ notice }: { notice: ErrorNotice }) {
  const [pending, setPending] = useState(false)
  if (notice.state === 'reported')
    return (
      <Stack gap="xs">
        <Text size="sm" role="status" style={{ overflowWrap: 'anywhere' }}>
          This error was automatically reported. Reference: {notice.reference}
        </Text>
        <ReportProblem reference={notice.reference} />
      </Stack>
    )
  return (
    <Stack gap="xs" align="flex-start">
      <Text size="sm" role="alert">
        Automatic reporting failed.
      </Text>
      {notice.retry && (
        <Button
          variant="subtle"
          loading={pending}
          onClick={() => {
            setPending(true)
            void notice.retry?.().finally(() => setPending(false))
          }}
        >
          Try reporting again
        </Button>
      )}
    </Stack>
  )
}

export function ErrorReportNotice() {
  const notice = useSyncExternalStore(subscribeErrors, currentError, () => undefined)
  useEffect(() => {
    if (!notice) {
      hideNotification('error-inbox-latest')
      return
    }
    hideNotification('error-inbox-latest')
    showNotification({
      id: 'error-inbox-latest',
      color: 'red',
      title: 'Something went wrong',
      autoClose: false,
      closeButtonProps: { 'aria-label': 'Dismiss error report notice' },
      message: <NoticeContent notice={notice} />,
    })
  }, [notice])
  return null
}
