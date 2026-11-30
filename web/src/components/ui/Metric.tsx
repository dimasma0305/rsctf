import { Group, Paper, Stack, Text, ThemeIcon, useComputedColorScheme } from '@mantine/core'
import { Icon } from '@mdi/react'
import cx from 'clsx'
import { FC, ReactNode } from 'react'
import classes from '@Styles/Metric.module.css'

export interface MetricProps {
  label: ReactNode
  value: ReactNode
  /** Short explanation under the value (card variant only). */
  helper?: ReactNode
  /** Mantine color name. Shade is picked for readable contrast in each theme. */
  color?: string
  /** mdi path shown beside a card metric. */
  icon?: string
  /**
   * compact: value over label, for table cells and dense headers ·
   * card: bordered tile with label, value, helper, and optional icon.
   */
  variant?: 'compact' | 'card'
  className?: string
}

/** Readable text shade for a Mantine color in the current theme. */
export const readableMetricColor = (color: string, dark: boolean) => `${color}.${dark ? 4 : 9}`

/** The shared number-with-label display used by scoreboards, dashboards, and summaries. */
export const Metric: FC<MetricProps> = ({ label, value, helper, color, icon, variant = 'compact', className }) => {
  const dark = useComputedColorScheme('dark') === 'dark'
  const valueColor = color ? readableMetricColor(color, dark) : undefined

  if (variant === 'compact') {
    return (
      <Stack gap={1} ta="center" className={cx(classes.compact, className)}>
        <Text size="sm" fw={800} c={valueColor} className={classes.value}>
          {value}
        </Text>
        <Text size="xs" c="dimmed">
          {label}
        </Text>
      </Stack>
    )
  }

  return (
    <Paper component="article" withBorder p="md" radius="md" className={cx(classes.card, className)}>
      <Group justify="space-between" align="flex-start" wrap="nowrap">
        <Stack gap={2} miw={0}>
          <Text size="xs" fw={750} tt="uppercase" c="dimmed" className={classes.label}>
            {label}
          </Text>
          <Text c={valueColor} className={classes.cardValue}>
            {value}
          </Text>
          {helper && (
            <Text size="xs" c="dimmed">
              {helper}
            </Text>
          )}
        </Stack>
        {icon && (
          <ThemeIcon color={color} variant="light" size={42} radius="md">
            <Icon path={icon} size={1.05} aria-hidden="true" />
          </ThemeIcon>
        )}
      </Group>
    </Paper>
  )
}
