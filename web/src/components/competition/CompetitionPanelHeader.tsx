import { Badge, Tooltip } from '@mantine/core'
import { Icon } from '@mdi/react'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import panel from '@Styles/CompetitionPanel.module.css'

interface CompetitionPanelHeaderProps {
  title: string
  icon: string
  status?: string | null
  score?: { label: string; help: string }
  children?: ReactNode
}

const statusColor = (status?: string | null) => {
  switch (status) {
    case 'Ok':
      return 'teal'
    case 'Mumble':
      return 'yellow'
    case 'Offline':
      return 'red'
    default:
      return 'gray'
  }
}

export function CompetitionPanelHeader({ title, icon, status, score, children }: CompetitionPanelHeaderProps) {
  const { t } = useTranslation()
  return (
    <div className={panel.header}>
      <div className={panel.row}>
        <h3 className={`${panel.title} ${panel.row}`}>
          <Icon path={icon} size={0.8} color="var(--app-accent-text)" aria-hidden="true" />
          {title}
        </h3>
        <Badge size="lg" color={statusColor(status)} variant="dot" className={panel.status}>
          {status === 'InternalError'
            ? t('game.content.ad.checker_error', 'Checker error')
            : status ?? t('game.content.ad.no_checks_yet', 'no checks yet')}
        </Badge>
        {score && (
          <Tooltip
            withinPortal
            multiline
            maw="min(20rem, calc(100vw - 2rem))"
            events={{ hover: true, focus: true, touch: true }}
            label={score.help}
          >
            <span className={panel.multiplier} tabIndex={0}>
              {score.label}
            </span>
          </Tooltip>
        )}
      </div>
      {children}
    </div>
  )
}
