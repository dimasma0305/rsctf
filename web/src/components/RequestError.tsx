import { Text } from '@mantine/core'
import { useTranslation } from 'react-i18next'
import { RetryButton } from '@Components/ui/RetryButton'
import { StatusAlert } from '@Components/ui/StatusAlert'

/** Failed reads remain distinguishable from successfully loaded empty data. */
export function RequestError(props: {
  name: string
  stale?: boolean
  retrying?: boolean
  onRetry: () => Promise<unknown>
}) {
  const { t } = useTranslation()
  return (
    <StatusAlert
      tone="error"
      data-request-error
      title={t('interface.request.failed', { name: props.name })}
      action={<RetryButton loading={props.retrying} onRetry={props.onRetry} />}
    >
      <Text size="sm">{t(props.stale ? 'interface.request.stale' : 'interface.request.hint')}</Text>
    </StatusAlert>
  )
}
