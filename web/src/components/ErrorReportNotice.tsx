import { Text, Stack } from '@mantine/core'
import { showNotification, hideNotification } from '@mantine/notifications'
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { useTranslation } from 'react-i18next'
import { ReportProblem } from '@Components/ReportProblem'
import { ErrorReceipt } from '@Components/ui/ErrorReference'
import { RetryButton } from '@Components/ui/RetryButton'
import { currentError, subscribeErrors, type ErrorNotice } from '@Utils/ErrorTelemetry'

interface NoticeContentProps {
  notice: ErrorNotice
  onEdit: (editing: boolean) => void
  restoreFocus: boolean
}

function NoticeContent({ notice, onEdit, restoreFocus }: NoticeContentProps) {
  const { t } = useTranslation()
  const content = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // A queued replacement unmounts the original opener. Ordinary notifications
    // must never move focus. Skip the copy button nested inside the receipt.
    if (!restoreFocus || !content.current) return
    const action = content.current.querySelector<HTMLButtonElement>(':scope > button')
    ;(action ?? content.current).focus({ preventScroll: true })
  }, [restoreFocus])
  return (
    <Stack ref={content} gap="xs" tabIndex={-1}>
      {notice.state === 'reported' ? (
        <>
          <ErrorReceipt reference={notice.reference} />
          <ReportProblem reference={notice.reference} onEdit={onEdit} />
        </>
      ) : (
        <>
          <Text size="sm" role="alert">
            {t('common.error_report.failed', 'Automatic reporting failed.')}
          </Text>
          {notice.retry && (
            <RetryButton onRetry={notice.retry}>{t('common.error_report.retry', 'Try reporting again')}</RetryButton>
          )}
        </>
      )}
    </Stack>
  )
}

export function ErrorReportNotice() {
  const notice = useSyncExternalStore(subscribeErrors, currentError, () => undefined)
  const { t } = useTranslation()
  const [editing, setEditing] = useState(false)
  const shown = useRef<ErrorNotice | undefined>(undefined)
  const queued = useRef(false)
  useEffect(() => {
    // A newer receipt must not unmount an open form or reassign its draft.
    // Clearing the session still removes the notice immediately.
    if (notice && notice === shown.current) return
    if (notice && editing) {
      queued.current = true
      return
    }
    const restoreFocus = queued.current
    queued.current = false
    shown.current = notice
    hideNotification('error-inbox-latest')
    if (!notice) return
    showNotification({
      id: 'error-inbox-latest',
      color: 'red',
      title: t('common.error_report.title', 'Something went wrong'),
      autoClose: false,
      closeButtonProps: { 'aria-label': t('common.error_report.dismiss', 'Dismiss error report notice') },
      message: (
        <NoticeContent
          key={notice.state === 'reported' ? notice.reference : 'failed'}
          notice={notice}
          onEdit={setEditing}
          restoreFocus={restoreFocus}
        />
      ),
    })
  }, [notice, editing, t])
  return null
}
