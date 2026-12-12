import { Stack, Text } from '@mantine/core'

export const SwitchLabel = (title: string, description: string, error?: null | string) => (
  <Stack component="span" gap={4} data-switch-copy>
    <Text component="span" size="sm" fw={600}>
      {title}
    </Text>
    <Text component="span" size="xs" c="var(--app-text-muted)">
      {description}
    </Text>
    {error && (
      <Text component="span" size="xs" c="alert" fw={500}>
        {error}
      </Text>
    )}
  </Stack>
)
