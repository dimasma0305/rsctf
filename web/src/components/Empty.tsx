import { MantineSize, Stack, Text } from '@mantine/core'
import { mdiInbox } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import classes from '@Styles/Empty.module.css'

interface EmptyProps {
  bordered?: boolean
  title?: ReactNode
  description?: ReactNode
  action?: ReactNode
  fontSize?: string | MantineSize | undefined
  mdiPath?: string
  iconSize?: number
}

export const Empty: FC<EmptyProps> = (props) => {
  const { t } = useTranslation()
  const description = props.description ?? (props.title ? null : t('common.content.no_data'))
  const compact = !props.bordered && !props.action && !(props.title && description)

  return (
    <Stack
      align="center"
      data-border={props.bordered || undefined}
      data-compact={compact || undefined}
      className={classes.box}
    >
      <div className={classes.summary} role="status" aria-live="polite" aria-atomic="true">
        <span className={classes.icon} aria-hidden="true">
          <Icon path={props.mdiPath ?? mdiInbox} size={props.iconSize ?? 1} />
        </span>
        <div className={classes.copy}>
          {props.title && (
            <Text component="div" size={compact ? 'md' : 'lg'} className={classes.title}>
              {props.title}
            </Text>
          )}
          {description && (
            <Text component="div" size={props.fontSize ?? 'sm'} className={classes.description}>
              {description}
            </Text>
          )}
        </div>
      </div>
      {props.action && <div className={classes.action}>{props.action}</div>}
    </Stack>
  )
}
