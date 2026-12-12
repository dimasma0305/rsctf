import { Center, Group, Loader, MantineSize, Stack, Text, VisuallyHidden } from '@mantine/core'
import { useReducedMotion } from '@mantine/hooks'
import { FC, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import classes from '@Styles/LoadingState.module.css'

export interface LoadingStateProps {
  /** What is loading. Announced to screen readers; shown when `showLabel` is set. */
  label?: string
  /**
   * section: centered in a panel (default) · inline: a small row inside text or a toolbar ·
   * page: fills most of the viewport while a whole page loads.
   */
  variant?: 'section' | 'inline' | 'page'
  /** Always show the label on pages, and by default in sections with reduced motion. */
  showLabel?: boolean
  /** Fixed height for a section placeholder, so content below does not jump. */
  height?: number | string
  color?: string
  /** Extra content under the spinner (for example a cancel button). */
  children?: ReactNode
}

const LOADER_SIZE: Record<NonNullable<LoadingStateProps['variant']>, MantineSize> = {
  inline: 'xs',
  section: 'sm',
  page: 'md',
}

/**
 * The shared loading indicator: one spinner size per context and one accessible
 * announcement, instead of a different `<Center><Loader/>` at every call site.
 */
export const LoadingState: FC<LoadingStateProps> = ({
  label,
  variant = 'section',
  showLabel,
  height,
  color,
  children,
}) => {
  const { t } = useTranslation()
  const reducedMotion = useReducedMotion()
  const visible = showLabel ?? (variant === 'page' || (variant === 'section' && reducedMotion))
  const text = label?.trim() || t('common.content.loading', 'Loading')
  const status = (
    <Group
      gap="xs"
      wrap="nowrap"
      role="status"
      aria-live="polite"
      aria-atomic="true"
      data-loading-state={variant}
      className={classes.status}
    >
      <Loader className={classes.spinner} size={LOADER_SIZE[variant]} color={color} aria-hidden="true" />
      {visible ? (
        <Text component="span" size="sm" className={classes.label}>
          {text}
        </Text>
      ) : (
        <VisuallyHidden>{text}</VisuallyHidden>
      )}
    </Group>
  )

  if (variant === 'inline') return status

  return (
    <Center py={height === undefined ? 'lg' : undefined} h={height ?? (variant === 'page' ? '60vh' : undefined)}>
      <Stack align="center" gap="sm" className={classes.content}>
        {status}
        {children}
      </Stack>
    </Center>
  )
}
