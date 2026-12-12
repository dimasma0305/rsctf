import { Group, Stack, Text, Title } from '@mantine/core'
import { FC, ReactNode } from 'react'
import classes from '@Styles/PageHeader.module.css'

interface PageHeaderProps {
  title: ReactNode
  description?: ReactNode
  eyebrow?: ReactNode
  actions?: ReactNode
  inlineActions?: boolean
}

export const PageHeader: FC<PageHeaderProps> = ({ title, description, eyebrow, actions, inlineActions }) => (
  <Group
    component="header"
    justify="space-between"
    align="center"
    gap="lg"
    wrap="wrap"
    className={classes.root}
    data-inline-actions={inlineActions || undefined}
  >
    <Stack gap={4} className={classes.copy}>
      {eyebrow && <Text className={classes.eyebrow}>{eyebrow}</Text>}
      <Title order={1} className={classes.title}>
        {title}
      </Title>
      {description && (
        <Text size="sm" className={classes.description}>
          {description}
        </Text>
      )}
    </Stack>
    {actions && (
      <Group gap="xs" className={classes.actions}>
        {actions}
      </Group>
    )}
  </Group>
)
