import { ActionIcon, Button, CopyButton, Tooltip } from '@mantine/core'
import { mdiCheck, mdiContentCopy, mdiEyeOffOutline, mdiEyeOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { type ReactNode, useId, useLayoutEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import panel from '@Styles/CompetitionPanel.module.css'

interface CompetitionValueProps {
  label: ReactNode
  value: string
  displayValue?: string
  copyLabel: string
  sensitive?: boolean
  muted?: boolean
}

export function CompetitionValue({
  label,
  value,
  displayValue = value,
  copyLabel,
  sensitive = false,
  muted,
}: CompetitionValueProps) {
  const { t } = useTranslation()
  const labelId = useId()
  const valueId = useId()
  const [revealed, setRevealed] = useState(false)
  // A reveal applies only to the current value, even if the panel stays mounted between rounds.
  useLayoutEffect(() => setRevealed(false), [value])
  const hidden = sensitive && !revealed
  const visibilityLabel = hidden
    ? t('common.button.show_value', 'Show value')
    : t('common.button.hide_value', 'Hide value')

  return (
    <div className={panel.field} role="group" aria-labelledby={labelId}>
      <div id={labelId} className={panel.label}>
        {label}
      </div>
      <div className={panel.fieldActions}>
        <CopyButton value={value}>
          {({ copied, copy }) => {
            const action = copied ? t('game.tooltip.copy.copied', 'Copied') : copyLabel
            return (
              <Tooltip label={action} multiline maw="min(20rem, 90vw)" events={{ hover: true, focus: true, touch: false }}>
                <Button
                  type="button"
                  variant="subtle"
                  size="xs"
                  className={panel.copy}
                  data-muted={muted || hidden || undefined}
                  aria-label={action}
                  aria-describedby={hidden ? undefined : valueId}
                  rightSection={<Icon path={copied ? mdiCheck : mdiContentCopy} size={0.8} aria-hidden="true" />}
                  onClick={copy}
                >
                  <span className={panel.value} id={valueId} aria-hidden={hidden || undefined}>
                    {hidden ? '•••• ••••' : displayValue}
                  </span>
                </Button>
              </Tooltip>
            )
          }}
        </CopyButton>
        {sensitive && (
          <Tooltip label={visibilityLabel} events={{ hover: true, focus: true, touch: false }}>
            <ActionIcon
              type="button"
              size="md"
              aria-label={visibilityLabel}
              aria-controls={valueId}
              onClick={() => setRevealed((current) => !current)}
            >
              <Icon path={hidden ? mdiEyeOutline : mdiEyeOffOutline} size={0.85} aria-hidden="true" />
            </ActionIcon>
          </Tooltip>
        )}
      </div>
    </div>
  )
}
