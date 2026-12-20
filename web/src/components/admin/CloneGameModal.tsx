import { Button, Group, List, Modal, ModalProps, Stack, Switch, Text, TextInput } from '@mantine/core'
import { DateTimePicker } from '@mantine/dates'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiContentDuplicate } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, type MutableRefObject, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { createUuid } from '@Utils/Uuid'
import { showErrorMsg } from '@Utils/Shared'
import { StatusAlert } from '@Components/ui/StatusAlert'
import api, { GameInfoModel } from '@Api'

interface CloneGameModalProps extends ModalProps {
  game: GameInfoModel | null
}

interface CloneOperationOwner {
  scope: string
  operationId: string
}

const CLONE_OPERATION_KEY = 'rsctf:clone-game-operation'

const observedRevisions = (game?: GameInfoModel | null) => {
  const source = game?.configurationRevision
  const challenges = game?.challengeConfigurationRevision
  if (typeof source !== 'number' || !Number.isSafeInteger(source) || source < 1 ||
      typeof challenges !== 'number' || !Number.isSafeInteger(challenges) || challenges < 1) return null
  return { source, challenges }
}

const retainCloneOperation = (ownerRef: MutableRefObject<CloneOperationOwner | null>, scope: string) => {
  if (ownerRef.current?.scope === scope) return ownerRef.current.operationId
  let owner: CloneOperationOwner | null = null
  try {
    const stored = sessionStorage.getItem(CLONE_OPERATION_KEY)
    const candidate = stored ? (JSON.parse(stored) as Partial<CloneOperationOwner>) : null
    if (candidate?.scope === scope && typeof candidate.operationId === 'string') {
      owner = { scope, operationId: candidate.operationId }
    }
  } catch {
    // Privacy-restricted browsers still retain the in-memory owner.
  }
  owner ??= { scope, operationId: createUuid() }
  ownerRef.current = owner
  try {
    sessionStorage.setItem(CLONE_OPERATION_KEY, JSON.stringify(owner))
  } catch {
    // The in-memory owner remains authoritative for this modal lifetime.
  }
  return owner.operationId
}

const clearCloneOperation = (ownerRef: MutableRefObject<CloneOperationOwner | null>, operationId: string) => {
  if (ownerRef.current?.operationId !== operationId) return
  ownerRef.current = null
  try {
    sessionStorage.removeItem(CLONE_OPERATION_KEY)
  } catch {
    // The committed operation no longer needs browser recovery.
  }
}

export const CloneGameModal: FC<CloneGameModalProps> = ({ game, ...props }) => {
  const { t } = useTranslation()
  const navigate = useNavigate()

  const [title, setTitle] = useState('')
  const [start, setStart] = useState<Date | null>(null)
  const [end, setEnd] = useState<Date | null>(null)
  const [includeChallenges, setIncludeChallenges] = useState(true)
  const [loading, setLoading] = useState(false)
  const inFlight = useRef(false)
  const operationOwner = useRef<CloneOperationOwner | null>(null)

  useEffect(() => {
    if (!inFlight.current) operationOwner.current = null
  }, [game?.id])

  const listRevisions = observedRevisions(game)
  const gameId = game?.id ?? 0
  const needsDetail = props.opened && gameId > 0 && listRevisions === null
  const detail = api.edit.useEditGetGame(gameId, { keepPreviousData: false }, needsDetail)
  const revisions = listRevisions ?? (detail.data?.id === gameId ? observedRevisions(detail.data) : null)
  const canSubmit = Boolean(revisions && title.trim().length >= 3 && start && end && end > start)

  const onClose = () => {
    if (inFlight.current) return
    setTitle('')
    setStart(null)
    setEnd(null)
    setIncludeChallenges(true)
    props.onClose()
  }

  const onClone = async () => {
    if (!gameId || !revisions || !start || !end || !canSubmit || inFlight.current) return
    inFlight.current = true
    setLoading(true)
    const scope = JSON.stringify({
      gameId,
      sourceRevision: revisions.source,
      challengeRevision: revisions.challenges,
      title: title.trim(),
      start: start.getTime(),
      end: end.getTime(),
      includeChallenges,
    })
    const operationId = retainCloneOperation(operationOwner, scope)
    try {
      const response = await api.edit.editCloneGame(gameId, {
        operationId,
        expectedSourceRevision: revisions.source,
        expectedChallengeRevision: revisions.challenges,
        title: title.trim(),
        startTimeUtc: start.getTime(),
        endTimeUtc: end.getTime(),
        includeChallenges,
      })
      const newId = response.data
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.cloned', `Game cloned successfully`),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      clearCloneOperation(operationOwner, operationId)
      inFlight.current = false
      onClose()
      navigate(`/admin/games/${newId}/info`)
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      inFlight.current = false
      setLoading(false)
    }
  }

  return (
    <Modal
      {...props}
      onClose={onClose}
      closeOnClickOutside={!loading}
      closeOnEscape={!loading}
      withCloseButton={!loading}
      title={
        <Group gap="xs">
          <Icon path={mdiContentDuplicate} size={0.9} />
          <Text fw="bold">
            {t('admin.button.games.clone', 'Clone Game')}: {game?.title}
          </Text>
        </Group>
      }
    >
      <Stack gap="sm">
        <Text size="sm" c="dimmed">
          {t(
            'admin.content.games.clone_summary',
            'Creates a new hidden event. Participants and scores are not copied.'
          )}
        </Text>
        <TextInput
          label={t('common.label.title')}
          placeholder={game ? t('admin.placeholder.games.clone_title', 'Copy of {{title}}', { title: game.title }) : ''}
          value={title}
          maxLength={128}
          disabled={loading}
          onChange={(e) => {
            operationOwner.current = null
            setTitle(e.currentTarget.value)
          }}
          error={
            title.length > 0 && title.trim().length < 3
              ? t('admin.error.games.title_too_short', 'At least 3 characters')
              : undefined
          }
        />
        <DateTimePicker
          label={t('admin.content.games.info.start_time')}
          value={start}
          disabled={loading}
          onChange={(e) => {
            operationOwner.current = null
            setStart(e ? new Date(e) : null)
          }}
          clearable
        />
        <DateTimePicker
          label={t('admin.content.games.info.end_time')}
          value={end}
          disabled={loading}
          minDate={start ?? undefined}
          onChange={(e) => {
            operationOwner.current = null
            setEnd(e ? new Date(e) : null)
          }}
          clearable
        />
        <Switch
          label={t('admin.label.games.clone_challenges', 'Clone challenges & flags')}
          checked={includeChallenges}
          disabled={loading}
          onChange={(e) => {
            operationOwner.current = null
            setIncludeChallenges(e.currentTarget.checked)
          }}
        />
        {includeChallenges && (
          <StatusAlert tone="info" title={t('admin.content.games.clone_runtime_title', 'Settings after cloning')}>
            <List size="sm">
              <List.Item>{t('admin.content.games.clone_hosting', 'A&D services use RSCTF hosting. Self-hosting is disabled.')}</List.Item>
              <List.Item>{t('admin.content.games.clone_access', 'Player self-reset and SSH flag proof are disabled.')}</List.Item>
              <List.Item>{t('admin.content.games.clone_network', 'A&D outbound access is disabled. The challenge network mode resets to Open.')}</List.Item>
              <List.Item>{t('admin.content.games.clone_scoring', 'Shared containers are disabled and the score curve resets to Standard.')}</List.Item>
            </List>
          </StatusAlert>
        )}
        {needsDetail && !revisions && (
          detail.isLoading ? (
            <Text size="sm" role="status">{t('admin.content.games.clone_loading_revisions', 'Checking the source event revision…')}</Text>
          ) : (
            <StatusAlert tone="error">
              <Stack gap="xs" align="start">
                <Text size="sm">{t('admin.content.games.clone_revision_unavailable', 'The source event revision could not be verified.')}</Text>
                <Button size="xs" variant="default" onClick={() => void detail.mutate()}>
                  {t('common.button.retry', 'Retry')}
                </Button>
              </Stack>
            </StatusAlert>
          )
        )}
        <Button
          fullWidth
          leftSection={<Icon path={mdiContentDuplicate} size={0.9} />}
          loading={loading}
          disabled={!canSubmit}
          onClick={onClone}
        >
          {t('admin.button.games.clone', 'Clone Game')}
        </Button>
      </Stack>
    </Modal>
  )
}
