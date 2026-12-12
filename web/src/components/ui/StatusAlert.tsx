import { Alert, AlertProps } from '@mantine/core'
import { mdiAlertCircleOutline, mdiAlertOutline, mdiCheckCircleOutline, mdiInformationOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

export type StatusTone = 'error' | 'warning' | 'info' | 'success' | 'neutral'

/** One mapping from meaning to color, icon, and announcement behavior. */
export const STATUS_TONES: Record<StatusTone, { color?: string; icon: string; role: 'alert' | 'status' }> = {
  error: { color: 'red', icon: mdiAlertCircleOutline, role: 'alert' },
  warning: { color: 'orange', icon: mdiAlertOutline, role: 'alert' },
  // No color: info notices follow the deployment's primary color.
  info: { icon: mdiInformationOutline, role: 'status' },
  success: { color: 'teal', icon: mdiCheckCircleOutline, role: 'status' },
  // Quiet context that needs no action: locked features, empty filters, unavailable extras.
  neutral: { color: 'gray', icon: mdiInformationOutline, role: 'status' },
}

export const STATUS_ICON_SIZE = 0.9

export interface StatusAlertProps extends Omit<AlertProps, 'color' | 'icon' | 'title' | 'role'> {
  tone: StatusTone
  title?: ReactNode
  children?: ReactNode
  /** Optional follow-up control, stacked below the message in narrow containers. */
  action?: ReactNode
  /** Replace the tone's icon when a notice needs a more specific symbol. */
  iconPath?: string
  /** Turn off the icon for dense inline notices. */
  hideIcon?: boolean
  /** Override the default live-region role (errors/warnings: alert, others: status). */
  role?: 'alert' | 'status' | 'note'
}

/**
 * The shared notice box. Every error, warning, info, and success message uses the
 * same color, icon, icon size, and screen-reader role for the same meaning.
 */
export const StatusAlert: FC<StatusAlertProps> = ({
  tone,
  title,
  children,
  action,
  iconPath,
  hideIcon,
  role,
  closeButtonLabel,
  ...props
}) => {
  const { t } = useTranslation()
  const preset = STATUS_TONES[tone]
  return (
    <Alert
      {...props}
      color={preset.color}
      role={role ?? preset.role}
      data-tone={tone}
      data-has-action={action ? true : undefined}
      closeButtonLabel={closeButtonLabel ?? t('common.button.close', 'Close')}
      title={title}
      icon={hideIcon ? undefined : <Icon path={iconPath ?? preset.icon} size={STATUS_ICON_SIZE} aria-hidden="true" />}
    >
      {action ? (
        <>
          {children && <div>{children}</div>}
          <div data-alert-action>{action}</div>
        </>
      ) : (
        children
      )}
    </Alert>
  )
}
