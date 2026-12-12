import { Badge, Code, Group, Modal, Stack, Text } from '@mantine/core'
import { mdiMinus, mdiPlus } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import type { TFunction } from 'i18next'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { RetryButton } from '@Components/ui/RetryButton'
import { STATUS_TONES, StatusAlert } from '@Components/ui/StatusAlert'
import { aiChatDelay } from '@Utils/AiChatLinks'
import { useLanguage } from '@Utils/I18n'
import { tryGetErrorMsg } from '@Utils/Shared'
import api, { type AiChatLinkEvent, type AiChatLinkRecord } from '@Api'
import classes from './MonitorRecords.module.css'

/** "4 min after solve": whole units, count-neutral abbreviations. */
export const aiChatDelayLabel = (t: TFunction, seconds: number) => {
  const { unit, count } = aiChatDelay(seconds)
  switch (unit) {
    case 'seconds':
      return t('game.ai_chat.delay.seconds', '{{count}} s after solve', { count })
    case 'minutes':
      return t('game.ai_chat.delay.minutes', '{{count}} min after solve', { count })
    case 'hours':
      return t('game.ai_chat.delay.hours', '{{count}} h after solve', { count })
    default:
      return t('game.ai_chat.delay.days', '{{count}} d after solve', { count })
  }
}

export interface AiChatHistoryModalProps {
  gameId: number
  /** The record whose history is shown; null keeps the dialog closed. */
  record: AiChatLinkRecord | null
  onClose: () => void
}

export const AiChatHistoryModal: FC<AiChatHistoryModalProps> = ({ gameId, record, onClose }) => {
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const { data, error, isLoading, mutate } = api.game.useGameGetAiChatLinkEvents(
    gameId,
    record?.participationId ?? 0,
    record?.challengeId ?? 0,
    { refreshInterval: 0, revalidateOnFocus: false, shouldRetryOnError: false, keepPreviousData: false },
    record !== null && gameId > 0
  )

  const actionLabel = (action: AiChatLinkEvent['action']) =>
    action === 'Created'
      ? t('game.ai_chat.history.action.created', 'Created')
      : action === 'Edited'
        ? t('game.ai_chat.history.action.edited', 'Edited')
        : t('game.ai_chat.history.action.cleared', 'Cleared')

  const time = (value: number) => (
    <time dateTime={new Date(value).toISOString()}>{dayjs(value).locale(locale).format('SL LTS')}</time>
  )

  const linkChange = (url: string, kind: 'added' | 'removed') => (
    <li key={`${kind}:${url}`} className={classes.change}>
      <Badge
        size="sm"
        variant="light"
        color={kind === 'added' ? STATUS_TONES.success.color : STATUS_TONES.warning.color}
        tt="none"
        leftSection={<Icon path={kind === 'added' ? mdiPlus : mdiMinus} size={0.55} aria-hidden="true" />}
      >
        {kind === 'added' ? t('game.ai_chat.history.added', 'Added') : t('game.ai_chat.history.removed', 'Removed')}
      </Badge>
      <Text size="xs" ff="monospace" td={kind === 'removed' ? 'line-through' : undefined} className={classes.literal}>
        {url}
      </Text>
    </li>
  )

  const eventItem = (event: AiChatLinkEvent) => {
    const declarationChanged = event.previousDeclaredNoAi !== event.declaredNoAi
    return (
      <li key={event.id} className={classes.event} data-ai-chat-event={event.action}>
        <Stack gap="xs">
          <Group gap="xs">
            <Badge size="sm" variant="light" tt="none">
              {actionLabel(event.action)}
            </Badge>
            <Text size="sm" fw={600}>
              {event.userName
                ? t('game.ai_chat.history.by', 'by {{user}}', { user: event.userName })
                : t('game.ai_chat.history.unknown_user', 'by an unknown user')}
            </Text>
          </Group>
          <div className={classes.metadata}>
            {time(event.occurredAt)}
            {event.secondsSinceSolve !== null && <span>{aiChatDelayLabel(t, event.secondsSinceSolve)}</span>}
            <span>{t('game.ai_chat.history.revision', 'revision {{revision}}', { revision: event.revision })}</span>
          </div>
          {declarationChanged && (
            <Text size="sm" fw={600}>
              {event.declaredNoAi
                ? t('game.ai_chat.history.declared_no_ai', 'Declared: no AI used')
                : t('game.ai_chat.history.withdrew_no_ai', 'Withdrew the "No AI used" declaration')}
            </Text>
          )}
          {(event.added.length > 0 || event.removed.length > 0) && (
            <ul className={classes.changes}>
              {event.added.map((url) => linkChange(url, 'added'))}
              {event.removed.map((url) => linkChange(url, 'removed'))}
            </ul>
          )}
          {event.networkHint && (
            <Text size="xs" c="dimmed">
              {t('game.ai_chat.history.network', 'Network')} <Code>{event.networkHint}</Code>
            </Text>
          )}
        </Stack>
      </li>
    )
  }

  return (
    <Modal
      opened={record !== null}
      onClose={onClose}
      size="min(40rem, calc(100vw - 1.5rem))"
      title={t('game.ai_chat.history.title', 'Disclosure history')}
      closeButtonProps={{ 'aria-label': t('common.button.close', 'Close') }}
      data-ai-chat-history
    >
      {record && (
        <Stack gap="sm">
          <div className={classes.context}>
            <Text size="sm" fw={650}>
              {record.teamName} · {record.challengeTitle}
            </Text>
            {record.solvedAt !== null && (
              <Text size="xs" c="var(--app-text-muted)">
                {t('game.ai_chat.solved_at', 'Solved {{time}}', {
                  time: dayjs(record.solvedAt).locale(locale).format('SL LTS'),
                })}
              </Text>
            )}
          </div>
          {isLoading && (
            <LoadingState variant="inline" showLabel label={t('game.ai_chat.history.loading', 'Loading history…')} />
          )}
          {error && (
            <StatusAlert tone="error" p="xs" action={<RetryButton onRetry={() => mutate()} />}>
              <Text size="sm">{tryGetErrorMsg(error, t)}</Text>
            </StatusAlert>
          )}
          {data && data.items.length === 0 && (
            <Text size="sm" c="dimmed">
              {t('game.ai_chat.history.empty', 'No changes were recorded.')}
            </Text>
          )}
          {data && data.items.length > 0 && (
            <ol
              className={classes.history}
              aria-label={t('game.ai_chat.history.list_label', 'Disclosure changes, oldest first')}
            >
              {data.items.map(eventItem)}
            </ol>
          )}
          {data?.truncated && (
            <Text size="xs" c="dimmed">
              {t('game.ai_chat.history.truncated', 'Only the first 200 changes are shown.')}
            </Text>
          )}
        </Stack>
      )}
    </Modal>
  )
}
