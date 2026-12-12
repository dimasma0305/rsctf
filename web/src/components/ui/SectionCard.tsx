import { Group, Paper, PaperProps, Stack, Text, Title, TitleOrder } from '@mantine/core'
import { Icon } from '@mdi/react'
import cx from 'clsx'
import { FC, ReactNode, useId } from 'react'
import classes from '@Styles/SectionCard.module.css'

export interface SectionCardProps extends Omit<PaperProps, 'title' | 'p' | 'radius' | 'withBorder'> {
  title?: ReactNode
  /** Heading level for the title. Pages own one h1, so sections default to h2. */
  order?: TitleOrder
  description?: ReactNode
  /** mdi path shown before the title. */
  icon?: string
  /** Controls aligned to the right of the title (buttons, menus, badges). */
  actions?: ReactNode
  /** md for page sections (default), sm for nested or dense panels. */
  density?: 'md' | 'sm'
  children?: ReactNode
}

/**
 * The shared bordered panel: one padding, radius, border, and heading layout for
 * every page section, instead of a slightly different `<Paper withBorder>` per page.
 * A titled section is labelled by its heading for assistive technology.
 */
export const SectionCard: FC<SectionCardProps> = ({
  title,
  order = 2,
  description,
  icon,
  actions,
  density = 'md',
  children,
  className,
  ...props
}) => {
  const headingId = useId()
  const hasHeader = title !== undefined || actions !== undefined

  return (
    <Paper
      component="section"
      withBorder
      radius={density === 'sm' ? 'md' : 'lg'}
      p={density}
      aria-labelledby={title !== undefined ? headingId : undefined}
      data-density={density}
      className={cx(classes.root, className)}
      {...props}
    >
      <Stack gap={density === 'md' ? 'md' : 'sm'}>
        {hasHeader && (
          <Group justify="space-between" align="center" gap="sm" wrap="wrap" className={classes.header}>
            <Stack gap={4} miw={0} className={classes.heading}>
              {title !== undefined && (
                <Group gap="xs" wrap="nowrap" align="center">
                  {icon && <Icon path={icon} size={0.9} aria-hidden="true" className={classes.icon} />}
                  <Title order={order} id={headingId} className={classes.title} data-density={density}>
                    {title}
                  </Title>
                </Group>
              )}
              {description && (
                <Text size="sm" className={classes.description}>
                  {description}
                </Text>
              )}
            </Stack>
            {actions && (
              <Group gap="xs" wrap="wrap" className={classes.actions}>
                {actions}
              </Group>
            )}
          </Group>
        )}
        {children}
      </Stack>
    </Paper>
  )
}
