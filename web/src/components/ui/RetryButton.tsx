import { Button } from '@mantine/core'
import { mdiRefresh } from '@mdi/js'
import { Icon } from '@mdi/react'
import { ReactNode, useState } from 'react'
import { useTranslation } from 'react-i18next'

interface RetryButtonProps {
  children?: ReactNode
  loading?: boolean
  onRetry: () => Promise<unknown>
}

export function RetryButton({ children, loading, onRetry }: RetryButtonProps) {
  const { t } = useTranslation()
  const [pending, setPending] = useState(false)
  const busy = loading || pending

  const retry = async () => {
    if (busy) return
    setPending(true)
    // The owning read hook keeps its error visible if the refresh fails.
    await onRetry().catch(() => undefined)
    setPending(false)
  }

  return (
    <Button
      type="button"
      variant="default"
      leftSection={<Icon path={mdiRefresh} size={0.75} aria-hidden="true" />}
      loading={busy}
      aria-busy={busy}
      onClick={() => void retry()}
    >
      {children ?? t('interface.actions.retry')}
    </Button>
  )
}
