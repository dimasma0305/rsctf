import {
  Accordion,
  ActionIcon,
  Button,
  Drawer,
  DrawerProps,
  Group,
  Input,
  MultiSelect,
  ScrollArea,
  SimpleGrid,
  Stack,
  Text,
  TextInput,
} from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiClose, mdiDiceMultiple, mdiMinusCircle } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ScrollingText } from '@Components/ScrollingText'
import { PermissionDot, PermissionSelector } from '@Components/admin/PermissionSelector'
import { createUuid } from '@Utils/Uuid'
import { PERMISSION_DEFINITIONS, permissionMaskToArray } from '@Utils/Permission'
import { randomInviteCode, showErrorMsg } from '@Utils/Shared'
import { ChallengeInfoModel, Division, DivisionCreateModel, DivisionEditModel, GamePermission } from '@Api'
import api from '@Api'

interface DivisionEditDrawerProps extends DrawerProps {
  gameId: number
  division?: Division | null
  challenges: ChallengeInfoModel[] | null
  onDivisionSaved: (division: Division) => void
}

type ChallengePermissionState = Record<number, number>

export const DivisionEditDrawer: FC<DivisionEditDrawerProps> = ({
  gameId,
  division,
  challenges,
  onDivisionSaved,
  ...drawerProps
}) => {
  const { t } = useTranslation()

  const {
    opened,
    onClose,
    title,
    size,
    position,
    closeOnClickOutside,
    overlayProps: incomingOverlayProps,
    ...restDrawerProps
  } = drawerProps

  const overlayProps = { blur: 3, backgroundOpacity: 0.55, ...(incomingOverlayProps ?? {}) }

  const [name, setName] = useState('')
  const [inviteCode, setInviteCode] = useState('')
  const [defaultPermissions, setDefaultPermissions] = useState<number>(GamePermission.All)
  const [selectedChallenges, setSelectedChallenges] = useState<string[]>([])
  const [challengePermissions, setChallengePermissions] = useState<ChallengePermissionState>({})
  const [loading, setLoading] = useState(false)
  const mutationOwner = useRef(false)
  const operationId = useRef<string | null>(null)

  const challengeMap = useMemo(() => {
    const map = new Map<number, ChallengeInfoModel>()
    challenges?.forEach((challenge) => {
      if (challenge.id !== undefined && challenge.id !== null) {
        map.set(challenge.id, challenge)
      }
    })
    return map
  }, [challenges])

  const challengeOptions = useMemo(() => {
    const options = (challenges ?? [])
      .filter((challenge) => challenge.id !== undefined && challenge.id !== null)
      .map((challenge) => ({
        value: challenge.id!.toString(),
        label: challenge.title ?? `${t('common.label.challenge')} #${challenge.id}`,
      }))

    selectedChallenges.forEach((value) => {
      if (!options.find((option) => option.value === value)) {
        options.push({
          value,
          label: t('admin.content.games.divisions.unknown_challenge', { id: Number(value) }),
        })
      }
    })

    return options.sort((a, b) => a.label.localeCompare(b.label))
  }, [challenges, selectedChallenges, t])

  const sortedSelected = useMemo(() => {
    return [...selectedChallenges].sort((a, b) => {
      const left = challengeMap.get(Number(a))?.title ?? `#${a}`
      const right = challengeMap.get(Number(b))?.title ?? `#${b}`
      return left.localeCompare(right)
    })
  }, [challengeMap, selectedChallenges])

  const resetForm = () => {
    setName(division?.name ?? '')
    setInviteCode(division?.inviteCode ?? '')
    setDefaultPermissions(division?.defaultPermissions ?? GamePermission.All)

    const configs = division?.challengeConfigs ?? []
    const overrides: ChallengePermissionState = {}
    const ids = configs.map((config) => {
      overrides[config.challengeId] = config.permissions ?? GamePermission.All
      return config.challengeId.toString()
    })

    setSelectedChallenges(ids)
    setChallengePermissions(overrides)
  }

  useEffect(() => {
    if (opened) {
      resetForm()
      setLoading(false)
      operationId.current = null
    }
  }, [division, opened])

  const handleChallengeSelection = (values: string[]) => {
    setSelectedChallenges(values)
    setChallengePermissions((prev) => {
      const next: ChallengePermissionState = { ...prev }

      Object.keys(next).forEach((key) => {
        if (!values.includes(key)) {
          delete next[Number(key)]
        }
      })

      values.forEach((value) => {
        const id = Number(value)
        if (!(id in next)) {
          next[id] = defaultPermissions
        }
      })

      return next
    })
  }

  const handleOverrideChange = (challengeId: number, permissions: number) => {
    setChallengePermissions((prev) => ({ ...prev, [challengeId]: permissions }))
  }

  const getChallengeTitle = (id: number) =>
    challengeMap.get(id)?.title ?? t('admin.content.games.divisions.unknown_challenge', { id })

  const buildModel = (trimmedName: string): DivisionCreateModel => ({
    name: trimmedName,
    inviteCode: inviteCode.trim(),
    defaultPermissions,
    challengeConfigs: selectedChallenges.map((value) => {
      const id = Number(value)
      return {
        challengeId: id,
        permissions: challengePermissions[id] ?? defaultPermissions,
      }
    }),
  })

  const handleSubmit = async () => {
    if (mutationOwner.current) return
    const trimmedName = name.trim()
    if (!trimmedName) {
      showNotification({
        color: 'red',
        message: t('common.error.empty'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }

    const model = buildModel(trimmedName)
    mutationOwner.current = true
    setLoading(true)

    try {
      if (division) {
        const desiredConfigs = [...(model.challengeConfigs ?? [])].sort((a, b) => a.challengeId - b.challengeId)
        const currentConfigs = [...(division.challengeConfigs ?? [])]
          .map((config) => ({
            challengeId: config.challengeId,
            permissions: config.permissions ?? GamePermission.All,
          }))
          .sort((a, b) => a.challengeId - b.challengeId)
        const edit: DivisionEditModel = {
          operationId: operationId.current ?? createUuid(),
          expectedRevision: division.revision,
        }
        operationId.current = edit.operationId
        if (model.name !== division.name) edit.name = model.name
        if ((model.inviteCode ?? '') !== (division.inviteCode ?? '')) {
          edit.inviteCode = model.inviteCode?.trim() ? model.inviteCode : null
        }
        if (model.defaultPermissions !== division.defaultPermissions) edit.defaultPermissions = model.defaultPermissions
        if (JSON.stringify(desiredConfigs) !== JSON.stringify(currentConfigs)) edit.challengeConfigs = desiredConfigs
        if (Object.keys(edit).length === 2) {
          onClose?.()
          return
        }
        const response = await api.edit.editUpdateDivision(gameId, division.id, edit)
        operationId.current = null

        showNotification({
          color: 'teal',
          message: t('admin.notification.games.divisions.updated'),
          icon: <Icon path={mdiCheck} size={1} />,
        })
        onDivisionSaved({ ...response.data, challengeConfigs: response.data.challengeConfigs ?? [] })
      } else {
        const created = await api.edit.editCreateDivision(gameId, model)

        showNotification({
          color: 'teal',
          message: t('admin.notification.games.divisions.created'),
          icon: <Icon path={mdiCheck} size={1} />,
        })
        onDivisionSaved({ ...created.data, challengeConfigs: created.data.challengeConfigs ?? [] })
      }

      onClose?.()
    } catch (error) {
      showErrorMsg(error, t)
    } finally {
      mutationOwner.current = false
      setLoading(false)
    }
  }

  const renderPermissionDots = (mask?: number | null, includeGlobal = false) => {
    const grantedValues = new Set(permissionMaskToArray(mask))
    const allDefinitions = PERMISSION_DEFINITIONS.filter((def) => includeGlobal || def.challengeScoped)

    return (
      <Group gap={6} wrap="wrap">
        {allDefinitions.map((definition) => (
          <PermissionDot key={definition.value} {...definition} granted={grantedValues.has(definition.value)} />
        ))}
      </Group>
    )
  }

  return (
    <Drawer
      {...restDrawerProps}
      opened={opened}
      title={title}
      size={size ?? 'xl'}
      position={position ?? 'right'}
      closeOnClickOutside={closeOnClickOutside ?? !loading}
      onClose={() => !loading && onClose?.()}
      overlayProps={overlayProps}
    >
      <Stack gap="sm">
        <SimpleGrid cols={{ base: 1, xs: 2 }} spacing="sm">
          <TextInput
            label={t('admin.content.games.divisions.form.name.label')}
            description={t('admin.content.games.divisions.form.name.description')}
            placeholder={t('admin.placeholder.games.divisions')}
            withAsterisk
            disabled={loading}
            value={name}
            onChange={(event) => setName(event.currentTarget.value)}
          />
          <TextInput
            label={t('admin.content.games.divisions.form.invite_code.label')}
            description={t('admin.content.games.divisions.form.invite_code.description')}
            placeholder={t('admin.content.games.info.invite_code.placeholder')}
            value={inviteCode}
            disabled={loading}
            onChange={(event) => setInviteCode(event.currentTarget.value)}
            rightSection={
              <ActionIcon
                disabled={loading}
                aria-label={t('admin.content.games.info.invite_code.generate', 'Generate invite code')}
                onClick={() => !loading && setInviteCode(randomInviteCode())}
              >
                <Icon path={mdiDiceMultiple} size={0.9} />
              </ActionIcon>
            }
          />
        </SimpleGrid>

        <Input.Wrapper
          label={t('admin.content.games.divisions.form.default_permissions.label')}
          description={t('admin.content.games.divisions.form.default_permissions.description')}
        >
          <PermissionSelector pt="md" value={defaultPermissions} onChange={setDefaultPermissions} disabled={loading} />
        </Input.Wrapper>

        <MultiSelect
          label={t('admin.content.games.divisions.form.challenge_overrides.label')}
          description={t('admin.content.games.divisions.form.challenge_overrides.description')}
          data={challengeOptions}
          value={selectedChallenges}
          onChange={handleChallengeSelection}
          searchable
          disabled={loading || !challenges}
          nothingFoundMessage={t('admin.content.nothing_found')}
          placeholder={t('admin.content.games.divisions.form.challenge_overrides.placeholder')}
        />

        {sortedSelected.length > 0 && (
          <ScrollArea type="auto" offsetScrollbars h={300}>
            <Accordion chevronPosition="left" variant="filled">
              {sortedSelected.map((value) => {
                const id = Number(value)
                return (
                  <Accordion.Item value={value} key={value}>
                    <Group gap={4} wrap="nowrap">
                      <Accordion.Control style={{ flex: 1, minWidth: 0 }}>
                        <Group gap="xs">
                          <Text size="sm" miw="2rem">{`#${id}`}</Text>
                          <ScrollingText text={getChallengeTitle(id)} w="12rem" />
                          {renderPermissionDots(challengePermissions[id])}
                        </Group>
                      </Accordion.Control>
                      <ActionIcon
                        color="red"
                        disabled={loading}
                        aria-label={t(
                          'admin.button.games.divisions.remove_challenge',
                          'Remove {{challenge}} override',
                          {
                            challenge: getChallengeTitle(id),
                          }
                        )}
                        onClick={() => handleChallengeSelection(selectedChallenges.filter((item) => item !== value))}
                      >
                        <Icon path={mdiMinusCircle} size={0.8} />
                      </ActionIcon>
                    </Group>
                    <Accordion.Panel>
                      <PermissionSelector
                        challengeScoped
                        value={challengePermissions[id] ?? defaultPermissions}
                        onChange={(permissions) => handleOverrideChange(id, permissions)}
                        disabled={loading}
                      />
                    </Accordion.Panel>
                  </Accordion.Item>
                )
              })}
            </Accordion>
          </ScrollArea>
        )}

        <Group justify="flex-end">
          <Button variant="default" disabled={loading} onClick={onClose}>
            {t('common.modal.cancel')}
          </Button>
          <Button onClick={handleSubmit} loading={loading}>
            {division ? t('admin.button.save') : t('admin.button.divisions.new')}
          </Button>
        </Group>
      </Stack>
    </Drawer>
  )
}
