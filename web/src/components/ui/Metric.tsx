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
  const valueColor = color ? readableMetricColor(color, dark) : 'var(--app-text-primary)'

  if (variant === 'compact') {
    return (
      <Stack gap={1} ta="center" className={cx(classes.compact, className)}>
        <Text size="sm" fw={700} c={valueColor} className={classes.value}>
          {value}
        </Text>
        <Text size="xs" c="var(--app-text-muted)">
          {label}
        </Text>
      </Stack>
    )
  }

  return (
    <Paper component="article" withBorder p="md" radius="lg" className={cx(classes.card, className)}>
      <Stack gap={4}>
        <Group justify="space-between" gap="xs" wrap="nowrap">
          <Text size="sm" fw={600} c="var(--app-text-secondary)">
            {label}
          </Text>
          {icon && (
            <ThemeIcon color={color} variant="light" size="md" radius="sm" className={classes.icon}>
              <Icon path={icon} size={0.8} aria-hidden="true" />
            </ThemeIcon>
          )}
        </Group>
        <Text c={valueColor} className={classes.cardValue} data-text={typeof value === 'string' || undefined}>
          {value}
        </Text>
        {helper && (
          <Text size="xs" c="var(--app-text-muted)">
            {helper}
          </Text>
        )}
      </Stack>
    </Paper>
  )
}
