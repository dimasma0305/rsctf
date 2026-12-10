import { Button, Text } from '@mantine/core'
import { useTranslation } from 'react-i18next'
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
      action={
        <Button variant="default" loading={props.retrying} onClick={() => void props.onRetry().catch(() => undefined)}>
          {t('interface.actions.retry')}
        </Button>
      }
    >
      <Text size="sm">{t(props.stale ? 'interface.request.stale' : 'interface.request.hint')}</Text>
    </StatusAlert>
  )
}
