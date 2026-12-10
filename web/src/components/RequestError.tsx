import { Button, Text, Group } from '@mantine/core'
import { useTranslation } from 'react-i18next'
import { ReportProblem } from '@Components/ReportProblem'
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
        <Group>
          <Button
            variant="default"
            loading={props.retrying}
            onClick={() => void props.onRetry().catch(() => undefined)}
          >
            {t('interface.actions.retry')}
          </Button>
          <ReportProblem />
        </Group>
      }
    >
      <Text size="sm">{t(props.stale ? 'interface.request.stale' : 'interface.request.hint')}</Text>
    </StatusAlert>
  )
}
