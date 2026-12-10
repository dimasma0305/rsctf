import { Text, Stack } from '@mantine/core'
import { showNotification, hideNotification } from '@mantine/notifications'
import { useEffect, useSyncExternalStore } from 'react'
import { ReportProblem } from '@Components/ReportProblem'
import { currentError, subscribeErrors } from '@Utils/ErrorTelemetry'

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
      message: (
        <Stack gap="xs">
          <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
            Reference: {notice.reference}
          </Text>
          <ReportProblem reference={notice.reference} />
        </Stack>
      ),
    })
  }, [notice])
  return null
}
