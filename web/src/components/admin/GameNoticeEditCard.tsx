import { ActionIcon, Badge, Card, Group, CardProps, Stack, Text } from '@mantine/core'
import { mdiCalendarClock, mdiDeleteOutline, mdiPencilOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { InlineMarkdown } from '@Components/MarkdownRenderer'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { useLanguage } from '@Utils/I18n'
import { GameNotice } from '@Api'

interface GameNoticeEditCardProps extends CardProps {
  gameNotice: GameNotice
  onDelete: () => void
  onEdit: () => void
}

export const GameNoticeEditCard: FC<GameNoticeEditCardProps> = ({ gameNotice, onDelete, onEdit, ...props }) => {
  const { locale } = useLanguage()
  const { t } = useTranslation()
  const isScheduled = new Date(gameNotice.time) > new Date()

  return (
    <Card {...props} withBorder radius="lg" p="md">
      <Group justify="space-between" align="flex-start">
        <Stack gap="xs" miw={0} style={{ flex: '1 1 18rem', overflowWrap: 'anywhere' }}>
          <InlineMarkdown source={gameNotice.values.at(-1) || ''} />
          <Group gap="xs">
            <Text size="xs" fw="bold" c="dimmed">
              {dayjs(gameNotice.time).locale(locale).format('#SLL LTS')}
            </Text>
            {isScheduled && (
              <Badge size="xs" color="orange" variant="light" leftSection={<Icon path={mdiCalendarClock} size={0.5} />}>
                {t('admin.label.games.notices.scheduled_badge')}
              </Badge>
            )}
          </Group>
        </Stack>
        <Group gap="xs" ml="auto" wrap="nowrap">
          <ActionIcon variant="default" onClick={onEdit} aria-label={t('common.button.edit', 'Edit notice')}>
            <Icon path={mdiPencilOutline} size={1} />
          </ActionIcon>
          <ActionIcon onClick={onDelete} color={ACTION_COLORS.destructive} aria-label={t('common.button.delete', 'Delete notice')}>
            <Icon path={mdiDeleteOutline} size={1} />
          </ActionIcon>
        </Group>
      </Group>
    </Card>
  )
}
