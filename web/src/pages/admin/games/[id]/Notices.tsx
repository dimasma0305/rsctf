import { Button, Divider, Stack, Text } from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiPlus } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { Empty } from '@Components/Empty'
import { InlineMarkdown } from '@Components/MarkdownRenderer'
import { GameNoticeEditCard } from '@Components/admin/GameNoticeEditCard'
import { GameNoticeEditModal } from '@Components/admin/GameNoticeEditModal'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { showErrorMsg } from '@Utils/Shared'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api, { GameNotice } from '@Api'

const GameNoticeEdit: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { data: gameNotices, mutate } = api.edit.useEditGetGameNotices(numId, OnceSWRConfig)

  const [isEditModalOpen, setIsEditModalOpen] = useState(false)
  const [activeGameNotice, setActiveGameNotice] = useState<GameNotice | null>(null)

  const { t } = useTranslation()

  // delete
  const modals = useModals()
  const onDeleteGameNotice = (gameNotice: GameNotice) => {
    modals.openConfirmModal({
      ...confirmationProps(t, t('admin.button.notices.delete')),
      children: (
        <Stack>
          <Text> {t('admin.content.games.notices.delete')}</Text>
          <Divider />
          <InlineMarkdown source={gameNotice.values.at(-1) || ''} />
        </Stack>
      ),
      onConfirm: () => onConfirmDelete(gameNotice),
      confirmProps: { color: 'red' },
    })
  }
  const onConfirmDelete = async (gameNotice: GameNotice) => {
    try {
      await api.edit.editDeleteGameNotice(numId, gameNotice.id)
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.notices.deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      mutate(gameNotices?.filter((t) => t.id !== gameNotice.id) ?? [])
    } catch (e) {
      showErrorMsg(e, t)
    }
  }

  return (
    <WithGameEditTab
      contentPos="right"
      head={
        <Button
          color={ACTION_COLORS.positive}
          leftSection={<Icon path={mdiPlus} size={1} />}
          onClick={() => {
            setActiveGameNotice(null)
            setIsEditModalOpen(true)
          }}
        >
          {t('admin.button.notices.new')}
        </Button>
      }
    >
      {!gameNotices?.length ? (
        <Empty
          bordered
          title={t('admin.content.games.notices.empty.title')}
          description={t('admin.content.games.notices.empty.description')}
        />
      ) : (
        <Stack gap="sm">
          {gameNotices.map((gameNotice) => (
            <GameNoticeEditCard
              w="100%"
              key={gameNotice.id}
              gameNotice={gameNotice}
              onDelete={() => {
                onDeleteGameNotice(gameNotice)
              }}
              onEdit={() => {
                setActiveGameNotice(gameNotice)
                setIsEditModalOpen(true)
              }}
            />
          ))}
        </Stack>
      )}
      <GameNoticeEditModal
        size="min(42rem, calc(100vw - 2rem))"
        title={activeGameNotice ? t('admin.button.notices.edit') : t('admin.button.notices.new')}
        opened={isEditModalOpen}
        onClose={() => setIsEditModalOpen(false)}
        gameNotice={activeGameNotice}
        mutateGameNotice={(gameNotice: GameNotice) => {
          mutate([gameNotice, ...(gameNotices?.filter((n) => n.id !== gameNotice.id) ?? [])])
        }}
      />
    </WithGameEditTab>
  )
}

export default GameNoticeEdit
