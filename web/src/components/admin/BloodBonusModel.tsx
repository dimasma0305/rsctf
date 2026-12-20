import { Button, Group, NumberInput, Stack, Text } from '@mantine/core'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { BloodBonus } from '@Utils/Shared'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api, { Role, SubmissionType } from '@Api'
import { useUser } from '@Hooks/useUser'
import { useServerNow } from '@Utils/ServerClock'
import { AccessibleModal, type AccessibleModalProps } from '@Components/AccessibleModal'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { RemoveBloodBonus } from './RemoveBloodBonus'
import {
  buildGameInfoUpdatePayload,
  type GameInfoSaveOperation,
  prepareGameInfoSave,
} from '../../pages/admin/games/[id]/gameInfoDraft'

const toNumber = (value: string | number) => {
  if (typeof value === 'string') {
    const val = Number(value)
    return isNaN(val) ? 0 : val
  }
  return value
}

export const BloodBonusModel: FC<AccessibleModalProps> = (props) => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { data: gameSource, error, mutate } = api.edit.useEditGetGame(numId, OnceSWRConfig)
  const [disabled, setDisabled] = useState(false)
  const [firstBloodBonus, setFirstBloodBonus] = useState(0)
  const [secondBloodBonus, setSecondBloodBonus] = useState(0)
  const [thirdBloodBonus, setThirdBloodBonus] = useState(0)
  const saveOperation = useRef<GameInfoSaveOperation | null>(null)

  const { t } = useTranslation()
  const { user } = useUser()
  const now = useServerNow().valueOf()
  const refresh = () => void mutate().catch(() => undefined)
  const canRemove = Boolean(props.opened && user?.role === Role.SuperAdmin && gameSource?.bloodBonus &&
    gameSource.start <= now && now < gameSource.end && (gameSource.freeze == null || now < gameSource.freeze))
  const wasEditable = useRef(false)
  const readOnlyStatus = useRef<HTMLParagraphElement>(null)

  useEffect(() => {
    if (props.opened && wasEditable.current && !canRemove && document.activeElement === document.body) {
      readOnlyStatus.current?.focus()
    }
    wasEditable.current = canRemove
  }, [canRemove, props.opened])

  useEffect(() => {
    if (gameSource) {
      const bonus = new BloodBonus(gameSource.bloodBonus)
      setFirstBloodBonus(bonus.getBonusNum(SubmissionType.FirstBlood))
      setSecondBloodBonus(bonus.getBonusNum(SubmissionType.SecondBlood))
      setThirdBloodBonus(bonus.getBonusNum(SubmissionType.ThirdBlood))
    }
  }, [gameSource])

  const onUpdate = async () => {
    if (!gameSource?.title) return
    setDisabled(true)

    try {
      const payload = buildGameInfoUpdatePayload(
        {
          ...gameSource,
          bloodBonus: BloodBonus.fromBonus(firstBloodBonus, secondBloodBonus, thirdBloodBonus).value,
        },
        {
          start: gameSource.start,
          end: gameSource.end,
          freeze: gameSource.freeze ?? null,
          writeupDeadline: gameSource.writeupDeadline ?? gameSource.end,
        },
        false
      )
      const prepared = prepareGameInfoSave(payload, saveOperation.current)
      saveOperation.current = prepared.operation
      const response = await api.edit.editUpdateGame(numId, prepared.payload)
      saveOperation.current = null
      await mutate(response.data, { revalidate: false })
      props.onClose()
    } finally {
      setDisabled(false)
    }
  }

  return (
    <AccessibleModal {...props} onClose={() => { if (!disabled) props.onClose() }}>
      {error ? (
        <StatusAlert tone="error" action={<Button onClick={refresh}>{t('common.button.retry', 'Retry')}</Button>}>
          {t('admin.bonus.unavailable')}
        </StatusAlert>
      ) : !gameSource ? <LoadingState showLabel /> : gameSource.start <= now ? <Stack>
        <Text>{t('admin.bonus.current', 'First / second / third blood bonuses')}</Text>
        <Text fw={600}>{firstBloodBonus / 10}% / {secondBloodBonus / 10}% / {thirdBloodBonus / 10}%</Text>
        {canRemove
          ? <RemoveBloodBonus key={numId} gameId={numId} setPending={setDisabled} onRecheck={refresh} onSaved={() => {
              void mutate({ ...gameSource, bloodBonus: 0 }).catch(() => undefined)
              props.onClose()
            }} />
          : <Text ref={readOnlyStatus} tabIndex={-1} role="status" size="sm">
              {t(gameSource.bloodBonus ? 'admin.bonus.locked' : 'admin.bonus.saved')}
            </Text>}
      </Stack> :
      <Stack>
        <Text>{t('admin.content.games.challenges.bonus.description')}</Text>
        <NumberInput
          label={t('admin.content.games.challenges.bonus.first_blood')}
          defaultValue={5}
          decimalScale={1}
          fixedDecimalScale
          min={0}
          step={1}
          max={100}
          disabled={disabled}
          value={firstBloodBonus / 10}
          onChange={(value) => setFirstBloodBonus(Math.floor(toNumber(value) * 10))}
        />
        <NumberInput
          label={t('admin.content.games.challenges.bonus.second_blood')}
          defaultValue={3}
          decimalScale={1}
          fixedDecimalScale
          min={0}
          step={1}
          max={100}
          disabled={disabled}
          value={secondBloodBonus / 10}
          onChange={(value) => setSecondBloodBonus(Math.floor(toNumber(value) * 10))}
        />
        <NumberInput
          label={t('admin.content.games.challenges.bonus.third_blood')}
          defaultValue={1}
          decimalScale={1}
          fixedDecimalScale
          min={0}
          step={1}
          max={100}
          disabled={disabled}
          value={thirdBloodBonus / 10}
          onChange={(value) => setThirdBloodBonus(Math.floor(toNumber(value) * 10))}
        />
        <Group grow m="auto" w="100%">
          <Button fullWidth disabled={disabled} onClick={onUpdate}>
            {t('admin.button.save')}
          </Button>
        </Group>
      </Stack>}
    </AccessibleModal>
  )
}
