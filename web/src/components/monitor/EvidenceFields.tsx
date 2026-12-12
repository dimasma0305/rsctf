import { ActionIcon, Text, Tooltip } from '@mantine/core'
import { useClipboard } from '@mantine/hooks'
import { mdiCheck, mdiChevronDown, mdiContentCopy } from '@mdi/js'
import { Icon } from '@mdi/react'
import { memo, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import classes from './EvidenceFields.module.css'

interface Field {
  label?: string
  value: string
}

export const CopyEvidenceValue = memo(({ value }: { value: string }) => {
  const { t } = useTranslation()
  const clipboard = useClipboard({ timeout: 1500 })
  const label = clipboard.copied ? t('common.tab.copied', 'Copied!') : t('common.tab.copy_value', 'Copy value')
  return (
    <Tooltip label={label} withArrow>
      <ActionIcon
        size="md"
        aria-label={label}
        onClick={(event) => {
          event.stopPropagation()
          clipboard.copy(value)
        }}
      >
        <Icon path={clipboard.copied ? mdiCheck : mdiContentCopy} size={0.75} aria-hidden />
      </ActionIcon>
    </Tooltip>
  )
})

// Keep every line, including unlabelled follow-up sentences. Split only
// recognisable field prefixes so timestamps and addresses stay intact.
function parseDetails(details: string): Field[] {
  return details
    .split(/\n|[;|]\s*(?=[\w -]+:\s)/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const field = line.match(/^([^:]{1,64}):\s+(.+)$/)
      if (!field) return { value: line }
      const [, label, value] = field
      return { label: label.toLowerCase() === 'summary' ? undefined : label, value }
    })
}

export const ReadableDetails = memo(({ details }: { details?: string | null }) => {
  const fields = useMemo(() => parseDetails(details ?? ''), [details])
  return fields.length ? (
    <EvidenceFields fields={fields} copyable />
  ) : (
    <Text size="sm" c="dimmed">
      —
    </Text>
  )
})

export function EvidenceFields({
  fields,
  copyable,
  limit = 3,
}: {
  fields: Field[]
  copyable?: boolean
  limit?: number
}) {
  const { t } = useTranslation()
  const renderField = ({ label, value }: Field, index: number) =>
    label ? (
      <dl key={index} className={classes.field}>
        <dt>{label}</dt>
        <dd>{value}</dd>
        {copyable && value.length > 20 && (
          <dd>
            <CopyEvidenceValue value={value} />
          </dd>
        )}
      </dl>
    ) : (
      <p key={index}>{value}</p>
    )
  return (
    <div className={classes.fields}>
      {fields.slice(0, limit).map(renderField)}
      {fields.length > limit && (
        <details className={classes.more}>
          <summary>
            <Icon path={mdiChevronDown} size={0.75} aria-hidden />
            {t('game.cheat_analysis.more_fields', '{{count}} more fields', { count: fields.length - limit })}
          </summary>
          {fields.slice(limit).map(renderField)}
        </details>
      )}
    </div>
  )
}
