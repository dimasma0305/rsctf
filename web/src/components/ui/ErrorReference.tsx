import { ActionIcon, CopyButton, Text, Tooltip } from '@mantine/core'
import { mdiCheck, mdiContentCopy } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useTranslation } from 'react-i18next'
import classes from '@Styles/ErrorReference.module.css'

export function ErrorReference({ value }: { value: string }) {
  const { t } = useTranslation()
  return (
    <div className={classes.reference}>
      <div>
        <span className={classes.label}>{t('common.error_report.reference', 'Reference:')}</span>{' '}
        <span className={classes.value}>{value}</span>
      </div>
      <CopyButton value={value}>
        {({ copied, copy }) => {
          const label = copied
            ? t('common.button.reference_copied', 'Reference copied')
            : t('common.button.copy_reference', 'Copy reference')
          return (
            <Tooltip label={label} withinPortal={false} events={{ hover: true, focus: true, touch: false }}>
              <ActionIcon type="button" variant="subtle" size="md" aria-label={label} onClick={copy}>
                <Icon path={copied ? mdiCheck : mdiContentCopy} size={0.8} aria-hidden="true" />
              </ActionIcon>
            </Tooltip>
          )
        }}
      </CopyButton>
    </div>
  )
}

export function ErrorReceipt({ reference }: { reference: string }) {
  const { t } = useTranslation()
  return (
    <Text component="div" size="sm" role="status">
      {t('common.error_report.reported', 'This error was automatically reported.')}{' '}
      <ErrorReference value={reference} />
    </Text>
  )
}
