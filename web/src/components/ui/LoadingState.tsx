import { Center, Group, Loader, MantineSize, Stack, Text, VisuallyHidden } from '@mantine/core'
import { FC, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

export interface LoadingStateProps {
  /** What is loading. Announced to screen readers; shown when `showLabel` is set. */
  label?: string
  /**
   * section: centered in a panel (default) · inline: a small row inside text or a toolbar ·
   * page: fills most of the viewport while a whole page loads.
   */
  variant?: 'section' | 'inline' | 'page'
  /** Show the label next to the spinner instead of only announcing it. */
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
  showLabel = variant === 'page',
  height,
  color,
  children,
}) => {
  const { t } = useTranslation()
  const text = label ?? t('common.content.loading', 'Loading')
  const spinner = <Loader size={LOADER_SIZE[variant]} color={color} aria-hidden="true" />
  const caption = showLabel ? (
    <Text size="sm" c="dimmed">
      {text}
    </Text>
  ) : (
    <VisuallyHidden>{text}</VisuallyHidden>
  )

  if (variant === 'inline') {
    return (
      <Group gap="xs" wrap="nowrap" role="status" aria-live="polite" data-loading-state="inline">
        {spinner}
        {caption}
      </Group>
    )
  }

  return (
    <Center
      role="status"
      aria-live="polite"
      data-loading-state={variant}
      py={height === undefined ? 'xl' : undefined}
      h={height ?? (variant === 'page' ? '60vh' : undefined)}
    >
      <Stack align="center" gap="sm">
        {spinner}
        {caption}
        {children}
      </Stack>
    </Center>
  )
}
