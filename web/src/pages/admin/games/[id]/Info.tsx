import {
  ActionIcon,
  Affix,
  Box,
  Button,
  Center,
  Divider,
  Grid,
  Group,
  Image,
  Input,
  Menu,
  NumberInput,
  Paper,
  SimpleGrid,
  Stack,
  Switch,
  Text,
  Textarea,
  TextInput,
  Title,
} from '@mantine/core'
import { DateTimePicker } from '@mantine/dates'
import { Dropzone } from '@mantine/dropzone'
import { useClipboard, useInputState } from '@mantine/hooks'
import { useModals } from '@mantine/modals'
import { notifications, showNotification, updateNotification } from '@mantine/notifications'
import {
  mdiCheck,
  mdiClipboard,
  mdiClose,
  mdiContentSaveOutline,
  mdiDatabaseExportOutline,
  mdiDeleteOutline,
  mdiDiceMultiple,
  mdiDotsHorizontal,
  mdiDownload,
  mdiFileDocumentCheckOutline,
  mdiImageMultipleOutline,
  mdiShieldLockOutline,
  mdiSwordCross,
  mdiTextBoxOutline,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import axios from 'axios'
import dayjs from 'dayjs'
import localizedFormat from 'dayjs/plugin/localizedFormat'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useParams } from 'react-router'
import { AccessibleModal } from '@Components/AccessibleModal'
import { IconTabs } from '@Components/IconTabs'
import { RequestError } from '@Components/RequestError'
import { AdPatchActivitySetting } from '@Components/admin/AdPatchActivitySetting'
import { OverallWeightsSetting, weightTotal } from '@Components/admin/OverallWeightsSetting'
import { SwitchLabel } from '@Components/admin/SwitchLabel'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { requireApiCollection } from '@Utils/ApiCollection'
import { downloadBlob } from '@Utils/ApiHelper'
import { BlobUploadOperation, retainBlobUploadOperation } from '@Utils/BlobUploadOperations'
import { controlJobResultCount, createOperationId, waitForControlJob } from '@Utils/ControlJobs'
import {
  clearEventVpnOverrideCreateOperation,
  clearEventVpnOverrideRevokeOperation,
  readEventVpnOverrideOperations,
  retainEventVpnOverrideCreateOperation,
  retainEventVpnOverrideRevokeOperation,
  type EventVpnOverrideCreateOperation,
  type EventVpnOverrideRevokeOperation,
} from '@Utils/EventVpnOverrideOperations'
import { isRetryableHttpError } from '@Utils/HttpError'
import { RetryableOperationKey } from '@Utils/RetryableOperationKey'
import { getInputNumber, randomInviteCode, showErrorMsg, tryGetErrorMsg } from '@Utils/Shared'
import { IMAGE_MIME_TYPES } from '@Utils/Shared'
import { MAX_TEAM_MEMBERS } from '@Utils/TeamPolicy'
import { createUuid } from '@Utils/Uuid'
import { useConfig } from '@Hooks/useConfig'
import { useAdminGame } from '@Hooks/useGame'
import { useUrlTab } from '@Hooks/useUrlTab'
import { useUser } from '@Hooks/useUser'
import { isPlatformAdmin } from '@Utils/AccountRoles'
import api, { EventVpnOverrideModel, Role } from '@Api'
import classes from '@Styles/AdminGameInfo.module.css'
import misc from '@Styles/Misc.module.css'
import {
  buildGameInfoUpdatePayload,
  competitionScheduleChange,
  CompatibleGameInfoModel,
  GameInfoSaveOperation,
  gameInfoDraftChanged,
  prepareGameInfoSave,
} from './gameInfoDraft'

dayjs.extend(localizedFormat)

const vpnOverrideSnapshot = (payload: unknown) => {
  const overrides = requireApiCollection<EventVpnOverrideModel>(payload, {
    itemKeys: ['overrides'],
    label: 'VPN override list',
  }).items
  const policyRevision =
    payload &&
    typeof payload === 'object' &&
    Number.isSafeInteger((payload as { policyRevision?: unknown }).policyRevision)
      ? ((payload as { policyRevision: number }).policyRevision ?? null)
      : null
  return { overrides, policyRevision }
}

const GameInfoEdit: FC = () => {
  const { id } = useParams()
  const numId = parseInt(id ?? '-1')
  const { game: gameSource, mutate, error: gameError } = useAdminGame(numId)
  const { user } = useUser()
  const { config } = useConfig()
  const [game, setGame] = useState<CompatibleGameInfoModel>()
  const navigate = useNavigate()

  const [disabled, setDisabled] = useState(false)
  const [generatingVariants, setGeneratingVariants] = useState(false)
  const [eventSecurityAction, setEventSecurityAction] = useState<string | null>(null)
  const variantJobRef = useRef<Promise<void> | null>(null)
  const derivationJobRef = useRef<Promise<void> | null>(null)
  const controlJobAbortRef = useRef(new AbortController())
  const [vpnOverrides, setVpnOverrides] = useState<EventVpnOverrideModel[]>([])
  const [vpnPolicyRevision, setVpnPolicyRevision] = useState<number>(1)
  const vpnMutationOwner = useRef(false)
  const createOverrideOperation = useRef<EventVpnOverrideCreateOperation | null>(null)
  const revokeOverrideOperations = useRef(new Map<string, EventVpnOverrideRevokeOperation>())
  const [overrideReason, setOverrideReason] = useState('')
  const [overrideMinutes, setOverrideMinutes] = useState<number | string>(15)
  const [purgeReason, setPurgeReason] = useState('')
  const [purgeTarget, setPurgeTarget] = useState<{ id: number; title: string; revision: number } | null>(null)
  const [purgeConfirmation, setPurgeConfirmation] = useState('')
  const deleting = useRef(false)
  const purgeOperation = useRef<{
    signature: string
    owner: RetryableOperationKey
  } | null>(null)
  const [start, setStart] = useInputState(dayjs())
  const [end, setEnd] = useInputState(dayjs())
  const [freeze, setFreeze] = useState<dayjs.Dayjs | null>(null)
  const [wpddl, setWpddl] = useInputState(3)
  const saveOwner = useRef(false)
  const saveOperation = useRef<GameInfoSaveOperation | null>(null)
  const saveAbort = useRef<AbortController | null>(null)
  const posterOperation = useRef<BlobUploadOperation | null>(null)

  const modals = useModals()
  const clipboard = useClipboard()

  const { t } = useTranslation()
  const isAdmin = isPlatformAdmin(user?.role)
  const adScoringStarted = game?.adScoringStartRound != null
  const kothScoringStarted = game?.kothScoringStartRound != null
  const engineScoringStarted = adScoringStarted || kothScoringStarted
  const overallStarted = engineScoringStarted || (!!gameSource && Date.now() >= gameSource.start)
  const canPurge = user?.role === Role.SuperAdmin && config.allowCompetitionHistoryPurge === true
  const purgeCurrent = canPurge && purgeTarget !== null && purgeTarget.id === numId &&
    gameSource?.id === numId && purgeTarget.title === gameSource.title &&
    purgeTarget.revision === gameSource.configurationRevision
  const purgeConfirmed = purgeCurrent && purgeConfirmation !== '' && purgeConfirmation === purgeTarget?.title
  const invalidWeights = game?.overallWeights != null && weightTotal(game.overallWeights) !== 100
  const kothEpochTicks = game?.kothEpochTicks ?? 12
  const kothCycleTicks = game?.kothCycleTicks ?? 3
  const kothCooldownTicks = game?.kothChampionCooldownTicks ?? 1
  const kothConfirmationTicks = game?.kothClaimConfirmationTicks ?? 2
  const kothCrownShapeError =
    kothEpochTicks < 2 || kothEpochTicks > 64
      ? t('admin.error.games.koth_epoch_range', 'KotH epoch length must be between 2 and 64 ticks.')
      : kothCycleTicks < 1 || kothCycleTicks > Math.floor(kothEpochTicks / 2) || kothEpochTicks % kothCycleTicks !== 0
        ? t(
            'admin.error.games.koth_cycle_shape',
            'Crown-cycle length must divide the epoch into at least two complete cycles.'
          )
        : kothCooldownTicks < 0 || kothCooldownTicks >= kothCycleTicks
          ? t('admin.error.games.koth_cooldown_range', 'Champion cooldown must be shorter than the crown cycle.')
          : kothConfirmationTicks < 1 || kothConfirmationTicks > kothCycleTicks
            ? t(
                'admin.error.games.koth_confirmation_range',
                'Claim confirmation must be between 1 tick and the crown-cycle length.'
              )
            : null

  const endError =
    end < start ? t('admin.error.games.end_before_start', 'End time must be after the start time.') : undefined
  const freezeError =
    freeze && (freeze.isBefore(start) || freeze.isAfter(end))
      ? t('admin.error.games.freeze_out_of_range', 'Freeze time must be between the start and end times.')
      : undefined
  const timeRangeInvalid = !!endError || !!freezeError
  const vpnPolicyChanged =
    !!game &&
    !!gameSource &&
    (game.vpnAccessRequired !== gameSource.vpnAccessRequired ||
      game.vpnBehaviorTelemetryEnabled !== gameSource.vpnBehaviorTelemetryEnabled ||
      game.vpnFlagScanEnabled !== gameSource.vpnFlagScanEnabled ||
      game.vpnProviderDnsTelemetryEnabled !== gameSource.vpnProviderDnsTelemetryEnabled ||
      game.vpnSourceAsnTelemetryEnabled !== gameSource.vpnSourceAsnTelemetryEnabled ||
      game.vpnDeviceSharingTelemetryEnabled !== gameSource.vpnDeviceSharingTelemetryEnabled)
  const vpnPolicyReasonInvalid =
    vpnPolicyChanged &&
    !(
      (game?.vpnPolicyChangeReason?.trim().length ?? 0) >= 8 && (game?.vpnPolicyChangeReason?.trim().length ?? 0) <= 512
    )
  const updatePayload = game
    ? buildGameInfoUpdatePayload(
        game,
        {
          start: start.valueOf(),
          end: end.valueOf(),
          freeze: freeze ? freeze.valueOf() : null,
          writeupDeadline: end.add(wpddl, 'h').valueOf(),
        },
        vpnPolicyChanged
      )
    : undefined
  const savedPayload = gameSource
    ? buildGameInfoUpdatePayload(
        gameSource,
        {
          start: gameSource.start,
          end: gameSource.end,
          freeze: gameSource.freeze ?? null,
          writeupDeadline: gameSource.writeupDeadline ?? gameSource.end,
        },
        false
      )
    : undefined
  const dirty = !!updatePayload && !!savedPayload && gameInfoDraftChanged(updatePayload, savedPayload)

  useEffect(() => {
    if (numId < 0) {
      showNotification({
        color: 'red',
        message: t('common.error.param_error'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      navigate('/admin/games')
      return
    }

    if (gameSource) {
      setGame(gameSource)
      setStart(dayjs(gameSource.start))
      setEnd(dayjs(gameSource.end))
      setFreeze(gameSource.freeze ? dayjs(gameSource.freeze) : null)

      const wpddl = dayjs(gameSource.writeupDeadline).diff(gameSource.end, 'h')
      setWpddl(wpddl < 0 ? 0 : wpddl)
    }
  }, [id, gameSource])

  useEffect(
    () => () => {
      saveAbort.current?.abort()
    },
    []
  )

  useEffect(() => {
    posterOperation.current = null
  }, [numId])

  useEffect(() => {
    if (numId < 0) {
      createOverrideOperation.current = null
      revokeOverrideOperations.current.clear()
      setOverrideReason('')
      setOverrideMinutes(15)
      return
    }
    const recovered = readEventVpnOverrideOperations(sessionStorage, numId)
    createOverrideOperation.current = recovered.create
    revokeOverrideOperations.current = new Map(recovered.revokes.map((operation) => [operation.overrideId, operation]))
    if (recovered.create) {
      setOverrideReason(recovered.create.reason)
      setOverrideMinutes(recovered.create.durationMinutes)
    } else {
      setOverrideReason('')
      setOverrideMinutes(15)
    }
  }, [numId])

  useEffect(() => {
    let cancelled = false
    if (!isAdmin || numId < 0) {
      setVpnOverrides([])
      return
    }
    api.eventSecurity
      .listVpnOverrides(numId)
      .then((response) => {
        if (!cancelled) {
          const snapshot = vpnOverrideSnapshot(response.data)
          setVpnOverrides(snapshot.overrides)
          if (snapshot.policyRevision !== null) setVpnPolicyRevision(snapshot.policyRevision)
        }
      })
      .catch(() => {
        if (!cancelled) setVpnOverrides([])
      })
    return () => {
      cancelled = true
    }
  }, [isAdmin, numId])

  const onUpdatePoster = async (file: File | undefined) => {
    if (!game || !file) return

    setDisabled(true)
    notifications.clean()
    showNotification({
      id: 'upload-poster',
      color: 'orange',
      message: t('admin.notification.games.info.poster.uploading'),
      loading: true,
      autoClose: false,
    })

    try {
      posterOperation.current = retainBlobUploadOperation(posterOperation.current, file)
      const res = await api.edit.editUpdateGamePoster(game.id!, { file }, posterOperation.current.id)
      posterOperation.current = null
      updateNotification({
        id: 'upload-poster',
        color: 'teal',
        message: t('admin.notification.games.info.poster.uploaded'),
        icon: <Icon path={mdiCheck} size={1} />,
        autoClose: true,
        loading: false,
      })
      mutate({ ...game, poster: res.data })
    } catch (err) {
      updateNotification({
        id: 'upload-poster',
        color: 'red',
        title: t('admin.notification.games.info.poster.upload_failed'),
        message: tryGetErrorMsg(err, t),
        icon: <Icon path={mdiClose} size={1} />,
        autoClose: true,
        loading: false,
      })
    } finally {
      setDisabled(false)
    }
  }

  const onUpdateInfo = async () => {
    if (!dirty || !updatePayload || saveOwner.current || invalidWeights) return
    if (!game?.title) {
      showNotification({
        color: 'orange',
        message: t('admin.notification.games.title_required', 'A game title is required.'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    if (timeRangeInvalid) {
      showNotification({
        color: 'orange',
        message: endError ?? freezeError,
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    if (kothCrownShapeError) {
      showNotification({
        color: 'orange',
        message: kothCrownShapeError,
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    if (vpnPolicyReasonInvalid) {
      showNotification({
        color: 'orange',
        message: t('admin.event_security.change_reason_required', 'Enter an 8–512 character policy change reason.'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    const controller = new AbortController()
    saveAbort.current?.abort()
    saveAbort.current = controller
    saveOwner.current = true

    try {
      const scheduleChange = gameSource && competitionScheduleChange(gameSource, updatePayload, Date.now())
      if (scheduleChange?.confirm) {
        const confirmed = await new Promise<boolean>((resolve) => {
          modals.openConfirmModal({
            closeButtonProps: { 'aria-label': t('common.close', 'Close') },
            title: scheduleChange.reopening
              ? t('admin.schedule.reopen_title', 'Reopen this competition?')
              : t('admin.schedule.change_title', 'Change the competition schedule?'),
            children: (
              <Stack gap="sm">
                <Text size="sm">
                  {t(
                    'admin.schedule.confirm_description',
                    'Scoring will use the revised time window. Earlier practice submissions inside that window can count. Existing evidence and findings are retained; anti-cheat resumes and finalizes again at the new deadline. Missing telemetry from the closed period cannot be recovered.'
                  )}
                </Text>
                <Text size="sm">
                  {dayjs(gameSource?.end).format('LLL')} → {end.format('LLL')}
                </Text>
              </Stack>
            ),
            labels: {
              confirm: t('admin.schedule.confirm', 'Save schedule'),
              cancel: t('common.modal.cancel', 'Cancel'),
            },
            onConfirm: () => resolve(true),
            onCancel: () => resolve(false),
            onClose: () => resolve(false),
          })
        })
        if (!confirmed || controller.signal.aborted) return
      }
      setDisabled(true)
      const prepared = prepareGameInfoSave(updatePayload, saveOperation.current)
      saveOperation.current = prepared.operation
      const response = await api.edit.editUpdateGame(game.id!, prepared.payload, { signal: controller.signal })
      if (saveAbort.current !== controller) return
      saveOperation.current = null
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.info.info_updated'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      await mutate(response.data, { revalidate: false })
      api.game.mutateGameGames()
    } catch (e) {
      if (!controller.signal.aborted) showErrorMsg(e, t)
    } finally {
      if (saveAbort.current === controller) {
        saveAbort.current = null
        saveOwner.current = false
        setDisabled(false)
      }
    }
  }

  const onConfirmDelete = async () => {
    if (deleting.current || !isAdmin || overallStarted || gameSource?.id !== numId) return

    deleting.current = true
    setDisabled(true)
    try {
      await api.edit.editDeleteGame(numId)
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.info.deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      navigate('/admin/games')
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      deleting.current = false
      setDisabled(false)
    }
  }

  const onConfirmPurge = async () => {
    if (deleting.current || disabled || !purgeConfirmed || !gameSource?.id || !purgeTarget) return
    const expectedConfigurationRevision = purgeTarget.revision
    const signature = JSON.stringify({
      gameId: gameSource.id,
      expectedConfigurationRevision,
      confirmationTitle: purgeConfirmation,
    })
    const previous = purgeOperation.current
    const operationOwner =
      previous?.signature === signature
        ? previous
        : {
            signature,
            owner: new RetryableOperationKey(
              createOperationId,
              `rsctf:event-purge:${gameSource.id}:${expectedConfigurationRevision}`
            ),
          }
    purgeOperation.current = operationOwner
    deleting.current = true
    setDisabled(true)
    try {
      const operationId = operationOwner.owner.claim()
      await api.edit.editPurgeGame(gameSource.id, {
        operationId,
        expectedConfigurationRevision,
        confirmationTitle: purgeConfirmation,
      })
      operationOwner.owner.complete(operationId)
      purgeOperation.current = null
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.info.purged', 'Event and competition history permanently deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      navigate('/admin/games')
    } catch (error) {
      operationOwner.owner.release()
      showErrorMsg(error, t)
      if (axios.isAxiosError(error) && error.response?.status === 409) void mutate()
    } finally {
      deleting.current = false
      setDisabled(false)
    }
  }

  const onCopyPublicKey = () => {
    clipboard.copy(game?.publicKey || '')
    showNotification({
      color: 'teal',
      message: t('admin.notification.games.info.public_key_copied'),
      icon: <Icon path={mdiCheck} size={1} />,
    })
  }

  const onExportGame = async () => {
    const gameId = game?.id
    if (!gameId) return

    await downloadBlob(
      `admin:game-export:${gameId}`,
      () => api.edit.editExportGame(gameId, { format: 'blob' }),
      setDisabled,
      t
    )
  }

  const confirmExportWithoutAttachments = () =>
    new Promise<boolean>((resolve) => {
      modals.openConfirmModal({
        title: t('admin.content.games.export_data.attachments_too_large.title'),
        children: <Text size="sm">{t('admin.content.games.export_data.attachments_too_large.body')}</Text>,
        labels: {
          confirm: t('admin.content.games.export_data.attachments_too_large.confirm'),
          cancel: t('common.modal.cancel', 'Cancel'),
        },
        onConfirm: () => resolve(true),
        onCancel: () => resolve(false),
        onClose: () => resolve(false),
      })
    })

  const onExportGameData = async () => {
    const gameId = game?.id
    if (!gameId) return

    await downloadBlob(
      `admin:game-data-export:${gameId}`,
      async () => {
        try {
          return await api.edit.editExportGameData(gameId, undefined, { format: 'blob' })
        } catch (err) {
          // The bundle cap (413) is recoverable: the organizer can keep every
          // score and record and leave the attachment files out.
          if (!axios.isAxiosError(err) || err.response?.status !== 413) throw err
          if (!(await confirmExportWithoutAttachments())) throw err
          return await api.edit.editExportGameData(gameId, { attachments: 'skip' }, { format: 'blob' })
        }
      },
      setDisabled,
      t
    )
  }

  useEffect(() => () => controlJobAbortRef.current.abort(), [])

  const onGenerateVariants = async () => {
    if (!game?.id) return
    if (variantJobRef.current) return variantJobRef.current
    const gameId = game.id
    const operationId = createOperationId()
    const task = (async () => {
      setGeneratingVariants(true)
      try {
        let job
        try {
          job = (await api.eventSecurity.generateVariants(gameId, operationId)).data
        } catch (startError) {
          try {
            job = (await api.eventSecurity.getControlJobByOperation(operationId)).data
          } catch {
            throw startError
          }
        }
        const completed = await waitForControlJob(job, controlJobAbortRef.current.signal)
        showNotification({
          color: 'teal',
          message: t('admin.event_security.variants_generated', '{{count}} deterministic variants generated', {
            count: controlJobResultCount(completed, 'generated'),
          }),
          icon: <Icon path={mdiCheck} size={1} />,
        })
      } catch (error) {
        if (!(error instanceof DOMException && error.name === 'AbortError')) showErrorMsg(error, t)
      } finally {
        setGeneratingVariants(false)
        variantJobRef.current = null
      }
    })()
    variantJobRef.current = task
    return task
  }

  const onDeriveFindings = async () => {
    if (!game?.id) return
    if (derivationJobRef.current) return derivationJobRef.current
    const gameId = game.id
    const operationId = createOperationId()
    const task = (async () => {
      setEventSecurityAction('derive')
      try {
        let job
        try {
          job = (await api.eventSecurity.deriveFindings(gameId, operationId)).data
        } catch (startError) {
          try {
            job = (await api.eventSecurity.getControlJobByOperation(operationId)).data
          } catch {
            throw startError
          }
        }
        const completed = await waitForControlJob(job, controlJobAbortRef.current.signal)
        showNotification({
          color: 'teal',
          message: t('admin.event_security.findings_derived', '{{count}} new context findings derived', {
            count: controlJobResultCount(completed, 'inserted'),
          }),
          icon: <Icon path={mdiCheck} size={1} />,
        })
      } catch (error) {
        if (!(error instanceof DOMException && error.name === 'AbortError')) showErrorMsg(error, t)
      } finally {
        setEventSecurityAction(null)
        derivationJobRef.current = null
      }
    })()
    derivationJobRef.current = task
    return task
  }

  const onCreateVpnOverride = async () => {
    if (!game?.id || vpnMutationOwner.current) return
    const reason = overrideReason.trim()
    const durationMinutes = Number(overrideMinutes)
    const reasonCharacters = Array.from(reason).length
    if (
      reasonCharacters < 8 ||
      reasonCharacters > 512 ||
      !Number.isInteger(durationMinutes) ||
      durationMinutes < 1 ||
      durationMinutes > 60
    ) {
      showNotification({
        color: 'orange',
        message: t(
          'admin.event_security.override_invalid',
          'Enter an 8–512 character reason and a duration from 1 to 60 minutes.'
        ),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    vpnMutationOwner.current = true
    setEventSecurityAction('override')
    const signature = `${reason}\0${durationMinutes}`
    const operation = retainEventVpnOverrideCreateOperation(
      sessionStorage,
      {
        gameId: game.id,
        signature,
        reason,
        durationMinutes,
        expectedPolicyRevision: vpnPolicyRevision,
      },
      createOverrideOperation.current,
      createUuid
    )
    createOverrideOperation.current = operation
    try {
      await api.eventSecurity.createVpnOverride(game.id, {
        reason,
        durationMinutes,
        operationId: operation.operationId,
        expectedPolicyRevision: operation.expectedPolicyRevision,
      })
      const refreshed = await api.eventSecurity.listVpnOverrides(game.id)
      const snapshot = vpnOverrideSnapshot(refreshed.data)
      setVpnOverrides(snapshot.overrides)
      if (snapshot.policyRevision !== null) setVpnPolicyRevision(snapshot.policyRevision)
      clearEventVpnOverrideCreateOperation(sessionStorage, game.id, operation.operationId)
      createOverrideOperation.current = null
      setOverrideReason('')
      showNotification({
        color: 'orange',
        message: t('admin.event_security.override_created', 'Temporary event VPN bypass created and audited.'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (error) {
      try {
        const refreshed = await api.eventSecurity.listVpnOverrides(game.id)
        const snapshot = vpnOverrideSnapshot(refreshed.data)
        setVpnOverrides(snapshot.overrides)
        if (snapshot.policyRevision !== null) setVpnPolicyRevision(snapshot.policyRevision)
      } catch {
        // Preserve the known operation for an explicit retry when reconciliation is unavailable.
      }
      if (!isRetryableHttpError(error)) {
        clearEventVpnOverrideCreateOperation(sessionStorage, game.id, operation.operationId)
        createOverrideOperation.current = null
      }
      showErrorMsg(error, t)
    } finally {
      vpnMutationOwner.current = false
      setEventSecurityAction(null)
    }
  }

  const onRevokeVpnOverride = async (overrideId: string) => {
    if (!game?.id || vpnMutationOwner.current) return
    vpnMutationOwner.current = true
    setEventSecurityAction(`revoke:${overrideId}`)
    const operation = retainEventVpnOverrideRevokeOperation(
      sessionStorage,
      {
        gameId: game.id,
        overrideId,
        expectedPolicyRevision: vpnPolicyRevision,
      },
      revokeOverrideOperations.current.get(overrideId) ?? null,
      createUuid
    )
    revokeOverrideOperations.current.set(overrideId, operation)
    try {
      await api.eventSecurity.revokeVpnOverride(game.id, overrideId, {
        operationId: operation.operationId,
        expectedPolicyRevision: operation.expectedPolicyRevision,
      })
      const refreshed = await api.eventSecurity.listVpnOverrides(game.id)
      const snapshot = vpnOverrideSnapshot(refreshed.data)
      setVpnOverrides(snapshot.overrides)
      if (snapshot.policyRevision !== null) setVpnPolicyRevision(snapshot.policyRevision)
      clearEventVpnOverrideRevokeOperation(sessionStorage, game.id, overrideId, operation.operationId)
      revokeOverrideOperations.current.delete(overrideId)
      showNotification({
        color: 'teal',
        message: t('admin.event_security.override_revoked', 'Event VPN bypass revoked.'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (error) {
      try {
        const refreshed = await api.eventSecurity.listVpnOverrides(game.id)
        const snapshot = vpnOverrideSnapshot(refreshed.data)
        setVpnOverrides(snapshot.overrides)
        if (snapshot.policyRevision !== null) setVpnPolicyRevision(snapshot.policyRevision)
      } catch {
        // Preserve the known operation for an explicit retry when reconciliation is unavailable.
      }
      if (!isRetryableHttpError(error)) {
        clearEventVpnOverrideRevokeOperation(sessionStorage, game.id, overrideId, operation.operationId)
        revokeOverrideOperations.current.delete(overrideId)
      }
      showErrorMsg(error, t)
    } finally {
      vpnMutationOwner.current = false
      setEventSecurityAction(null)
    }
  }

  const onPurgeTelemetry = async () => {
    if (!game?.id) return
    const reason = purgeReason.trim()
    if (reason.length < 8 || reason.length > 512) {
      showNotification({
        color: 'orange',
        message: t('admin.event_security.purge_reason_invalid', 'Enter an 8–512 character purge reason.'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    setEventSecurityAction('purge')
    try {
      const response = await api.eventSecurity.purgeTelemetry(game.id, { reason })
      setPurgeReason('')
      showNotification({
        color: 'teal',
        message: t(
          'admin.event_security.telemetry_purged',
          'Purged {{rows}} raw rows ({{bytes}} logical bytes); immutable findings were retained.',
          { rows: response.data.rowsRemoved, bytes: response.data.logicalBytesRemoved }
        ),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (error) {
      showErrorMsg(error, t)
    } finally {
      setEventSecurityAction(null)
    }
  }

  // Section tabs (mirrors /admin/settings): one category is shown at a time via the
  // IconTabs bar, and the Save action lives in a sticky bar at the bottom.
  const sections = [
    { key: 'general', icon: mdiTextBoxOutline, label: t('admin.content.games.info.section.general', 'General') },
    {
      key: 'content',
      icon: mdiImageMultipleOutline,
      label: t('admin.organizer.eventPage'),
    },
    {
      key: 'writeups',
      icon: mdiFileDocumentCheckOutline,
      label: t('admin.organizer.writeupSettings'),
    },
    {
      key: 'ad',
      icon: mdiSwordCross,
      label: t('admin.content.games.info.section.ad', 'Attack & Defense · King of the Hill'),
    },
    {
      key: 'security',
      icon: mdiShieldLockOutline,
      label: t('admin.event_security.section', 'Event security'),
    },
  ]
  const [activeSection, setActiveSection] = useUrlTab(
    'section',
    ['general', 'content', 'writeups', 'ad', 'security'],
    'general'
  )

  if (!gameSource && gameError) {
    return (
      <WithGameEditTab>
        <RequestError name={t('common.label.game')} onRetry={() => mutate()} />
      </WithGameEditTab>
    )
  }

  return (
    <WithGameEditTab
      isLoading={!game}
      eventTitle={gameSource?.title}
      eventActions={
        <Menu position="bottom-end" withinPortal>
          <Menu.Target>
            <Button
              variant="default"
              disabled={disabled || !game}
              leftSection={<Icon path={mdiDotsHorizontal} size={0.9} aria-hidden="true" />}
            >
              {t('admin.organizer.eventActions')}
            </Button>
          </Menu.Target>
          <Menu.Dropdown>
            <Menu.Item leftSection={<Icon path={mdiDownload} size={0.8} aria-hidden="true" />} onClick={onExportGame}>
              {t('admin.button.games.export')}
            </Menu.Item>
            <Menu.Item
              leftSection={<Icon path={mdiDatabaseExportOutline} size={0.8} aria-hidden="true" />}
              onClick={onExportGameData}
            >
              {t('admin.button.games.export_data')}
            </Menu.Item>
            <Menu.Item
              leftSection={<Icon path={mdiClipboard} size={0.8} aria-hidden="true" />}
              onClick={onCopyPublicKey}
            >
              {t('admin.button.games.copy_public_key')}
            </Menu.Item>
            {isAdmin && (
              <>
                <Menu.Divider />
                {overallStarted && !canPurge ? (
                  <Menu.Label>
                    {user?.role === Role.SuperAdmin
                      ? t('admin.content.games.info.purge.off', 'Permanent deletion is disabled on this server.')
                      : t('admin.content.games.info.purge.restricted', 'Only a Super Admin can delete a started competition.')}
                  </Menu.Label>
                ) : (
                  <Menu.Item
                    color="var(--app-danger-text)"
                    leftSection={<Icon path={mdiDeleteOutline} size={0.8} aria-hidden="true" />}
                    disabled={gameSource?.id !== numId || (canPurge && gameSource?.configurationRevision == null)}
                    onClick={() => {
                      if (gameSource?.id !== numId || !gameSource.title) return
                      if (canPurge) {
                        if (gameSource.configurationRevision == null) return
                        setPurgeConfirmation('')
                        setPurgeTarget({ id: numId, title: gameSource.title, revision: gameSource.configurationRevision })
                        return
                      }
                      modals.openConfirmModal({
                        ...confirmationProps(t, t('admin.button.games.delete')),
                        children: <Text size="sm">{t('admin.content.games.info.delete', { name: gameSource.title })}</Text>,
                        onConfirm: onConfirmDelete,
                        confirmProps: { color: ACTION_COLORS.destructive },
                      })
                    }}
                  >
                    {t('admin.content.games.info.purge.action', 'Delete competition')}
                  </Menu.Item>
                )}
              </>
            )}
          </Menu.Dropdown>
        </Menu>
      }
    >
      <AccessibleModal
        opened={purgeTarget !== null && purgeTarget.id === numId && canPurge}
        onClose={() => { if (!deleting.current) setPurgeTarget(null) }}
        title={t('admin.content.games.info.purge.dialog', 'Delete competition permanently?')}
        withCloseButton={!disabled}
        closeOnEscape={!disabled}
        closeOnClickOutside={!disabled}
      >
        <Stack gap="md">
          <Text size="sm">
            {t('admin.content.games.info.purge.warning',
              'This stops play immediately and permanently deletes the competition, its services, submissions, scores and history. You cannot undo this.')}
          </Text>
          <Text fw={600} style={{ overflowWrap: 'anywhere', whiteSpace: 'pre-wrap' }}>{purgeTarget?.title}</Text>
          <TextInput
            label={t('admin.content.games.info.purge.confirmation', 'Type the exact competition title to confirm')}
            value={purgeConfirmation}
            disabled={disabled || !purgeCurrent}
            error={purgeTarget && !purgeCurrent
              ? t('admin.content.games.info.purge.changed', 'The competition changed. Close this dialog and review the latest settings.')
              : undefined}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setPurgeConfirmation(event.currentTarget.value)}
          />
          <Group justify="flex-end">
            <Button data-autofocus variant="default" disabled={disabled} onClick={() => setPurgeTarget(null)}>
              {t('common.cancel', 'Cancel')}
            </Button>
            <Button
              color={ACTION_COLORS.destructive}
              disabled={!purgeConfirmed || disabled}
              loading={disabled}
              onClick={onConfirmPurge}
            >
              {t('admin.content.games.info.purge.confirm_button', 'Permanently delete')}
            </Button>
          </Group>
        </Stack>
      </AccessibleModal>
      <Stack gap="md" w="100%" pb={dirty ? 120 : 0} className={classes.formContent}>
        <IconTabs
          ariaLabel={t('admin.organizer.settings')}
          idPrefix="game-info"
          active={sections.findIndex((s) => s.key === activeSection)}
          onTabChange={(_, key) => setActiveSection(key)}
          tabs={sections.map((s) => ({
            tabKey: s.key,
            icon: <Icon path={s.icon} size={1} />,
            label: (
              <Text size="sm" fw={500}>
                {s.label}
              </Text>
            ),
          }))}
        />
        <Stack
          id="game-info-panel"
          role="tabpanel"
          aria-labelledby={`game-info-tab-${activeSection}`}
          tabIndex={0}
          gap="md"
        >
          {activeSection === 'general' && (
            <Stack gap="sm">
              <Title order={2}>{t('admin.organizer.schedule')}</Title>
              <SimpleGrid cols={{ base: 1, md: 2 }}>
                <TextInput
                  label={t('admin.content.games.info.title.label')}
                  description={t('admin.content.games.info.title.description')}
                  disabled={disabled}
                  value={game?.title ?? ''}
                  required
                  onChange={(e) => game && setGame({ ...game, title: e.target.value })}
                />
                <TextInput
                  label={t('admin.content.games.info.discord_webhook.label')}
                  description={t('admin.content.games.info.discord_webhook.description')}
                  placeholder={t('admin.content.games.info.discord_webhook.placeholder')}
                  value={game?.discordWebhook || ''}
                  disabled={disabled}
                  onChange={(e) => game && setGame({ ...game, discordWebhook: e.target.value })}
                />
              </SimpleGrid>
              <SimpleGrid cols={{ base: 1, md: 3 }}>
                <DateTimePicker
                  label={t('admin.content.games.info.start_time')}
                  size="sm"
                  value={start.toDate()}
                  valueFormat="L LT"
                  disabled={disabled}
                  clearable={false}
                  onChange={(e) => {
                    const newDate = dayjs(e)
                    setStart(newDate)
                    if (newDate && end < newDate) {
                      setEnd(newDate.add(2, 'h'))
                    }
                  }}
                  required
                />
                <DateTimePicker
                  label={t('admin.content.games.info.end_time')}
                  size="sm"
                  disabled={disabled}
                  minDate={start.toDate()}
                  value={end.toDate()}
                  valueFormat="L LT"
                  clearable={false}
                  onChange={(e) => {
                    setEnd(dayjs(e))
                  }}
                  error={endError}
                  required
                />
                <DateTimePicker
                  label={t('admin.content.games.info.freeze_time')}
                  size="sm"
                  disabled={disabled}
                  minDate={start.toDate()}
                  maxDate={end.toDate()}
                  value={freeze?.toDate() ?? null}
                  valueFormat="L LT"
                  clearable
                  onChange={(e) => setFreeze(e ? dayjs(e) : null)}
                  error={freezeError}
                />
              </SimpleGrid>
              <Text size="sm" c="dimmed">
                {t('admin.schedule.end_description')}
              </Text>
              <Divider my="xs" />
              <Title order={2}>{t('admin.organizer.access')}</Title>
              <SimpleGrid cols={{ base: 1, md: 3 }}>
                <NumberInput
                  label={t('admin.content.games.info.member_limit.label')}
                  description={t('admin.content.games.info.member_limit.description')}
                  disabled={disabled}
                  min={0}
                  max={MAX_TEAM_MEMBERS}
                  allowDecimal={false}
                  required
                  value={game?.teamMemberCountLimit ?? ''}
                  onChange={(e) => {
                    const number = getInputNumber(e)
                    if (!game || isNaN(number)) return
                    setGame({ ...game, teamMemberCountLimit: number })
                  }}
                />
                <NumberInput
                  label={t('admin.content.games.info.container_limit.label')}
                  description={t('admin.content.games.info.container_limit.description')}
                  disabled={disabled}
                  min={0}
                  required
                  value={game?.containerCountLimit ?? ''}
                  onChange={(e) => {
                    const number = getInputNumber(e)
                    if (!game || isNaN(number)) return
                    setGame({ ...game, containerCountLimit: number })
                  }}
                />
                <TextInput
                  label={t('admin.content.games.info.invite_code.label')}
                  description={t('admin.content.games.info.invite_code.description')}
                  placeholder={t('admin.content.games.info.invite_code.placeholder')}
                  value={game?.inviteCode || ''}
                  disabled={disabled}
                  onChange={(e) => game && setGame({ ...game, inviteCode: e.target.value })}
                  rightSectionWidth={48}
                  rightSection={
                    <ActionIcon
                      size="xl"
                      disabled={disabled}
                      aria-label={t('admin.content.games.info.invite_code.generate', 'Generate invite code')}
                      onClick={() => game && setGame({ ...game, inviteCode: randomInviteCode() })}
                    >
                      <Icon path={mdiDiceMultiple} size={0.9} />
                    </ActionIcon>
                  }
                />
                <Switch
                  disabled={disabled}
                  checked={game?.acceptWithoutReview ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.accept_without_review.label'),
                    t('admin.content.games.info.accept_without_review.description')
                  )}
                  onChange={(e) => game && setGame({ ...game, acceptWithoutReview: e.target.checked })}
                />
                <Switch
                  disabled={disabled}
                  checked={game?.practiceMode ?? true}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.practice_mode.label'),
                    t('admin.content.games.info.practice_mode.description')
                  )}
                  onChange={(e) => game && setGame({ ...game, practiceMode: e.target.checked })}
                />
                <Switch
                  disabled={disabled}
                  checked={game?.allowUserSubmissions ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.allow_user_submissions.label'),
                    t('admin.content.games.info.allow_user_submissions.description')
                  )}
                  onChange={(e) => game && setGame({ ...game, allowUserSubmissions: e.target.checked })}
                />
              </SimpleGrid>
              <Divider my="xs" />
              <Title order={2}>{t('admin.organizer.submissions')}</Title>
              <SimpleGrid cols={{ base: 1, md: 3 }}>
                <Switch
                  disabled={disabled}
                  checked={game?.aiChatLinksEnabled ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.ai_chat_links.label', 'AI chat links'),
                    t(
                      'admin.content.games.info.ai_chat_links.description',
                      'Let teams attach AI chat share links to solved challenges for organizer review. Off by default.'
                    )
                  )}
                  onChange={(e) => game && setGame({ ...game, aiChatLinksEnabled: e.target.checked })}
                />
                <Switch
                  disabled={disabled || !game?.aiChatLinksEnabled}
                  checked={game?.aiChatLinksRequired ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.ai_chat_links_required.label', 'Require disclosure after every solve'),
                    game?.aiChatLinksEnabled
                      ? t(
                          'admin.content.games.info.ai_chat_links_required.description',
                          'Teams must add AI chat links or declare "No AI used" for each solved challenge. The challenge dialog stays open until they do; scoring is unaffected.'
                        )
                      : t(
                          'admin.content.games.info.ai_chat_links_required.needs_links',
                          'Turn on AI chat links first; the requirement only applies while they are enabled.'
                        )
                  )}
                  onChange={(e) => game && setGame({ ...game, aiChatLinksRequired: e.target.checked })}
                />
                <Switch
                  disabled={disabled}
                  checked={game?.solverUploadsEnabled ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.solver_uploads.label', 'Solver uploads'),
                    t(
                      'admin.content.games.info.solver_uploads.description',
                      'Let teams upload the solver they used for a solved challenge so organizers can verify it. Optional for teams; off by default.'
                    )
                  )}
                  onChange={(e) => game && setGame({ ...game, solverUploadsEnabled: e.target.checked })}
                />
              </SimpleGrid>
            </Stack>
          )}
          {activeSection === 'writeups' && (
            <Stack gap="md">
              <Title order={2}>{t('admin.organizer.writeupSettings')}</Title>
              <SimpleGrid cols={{ base: 1, sm: 2 }}>
                <Switch
                  disabled={disabled}
                  checked={game?.writeupRequired ?? false}
                  classNames={{ root: misc.switchVerticalMiddle }}
                  label={SwitchLabel(
                    t('admin.content.games.info.writeup_required.label'),
                    t('admin.content.games.info.writeup_required.description')
                  )}
                  onChange={(e) => game && setGame({ ...game, writeupRequired: e.target.checked })}
                />
                <NumberInput
                  label={t('admin.content.games.info.writeup_deadline.label')}
                  description={t('admin.content.games.info.writeup_deadline.description')}
                  disabled={disabled}
                  min={0}
                  required
                  value={wpddl}
                  onChange={(e) => setWpddl(getInputNumber(e))}
                />
              </SimpleGrid>
              <Textarea
                label={t('admin.content.games.info.writeup_instruction')}
                description={t('admin.content.markdown_support')}
                value={game?.writeupNote ?? ''}
                w="100%"
                autosize
                disabled={disabled}
                minRows={4}
                maxRows={4}
                onChange={(e) => game && setGame({ ...game, writeupNote: e.target.value })}
              />
            </Stack>
          )}
          {activeSection === 'ad' && (
            <Stack gap="sm">
              <Title order={2}>{t('admin.content.games.info.section.ad', 'Attack & Defense · King of the Hill')}</Title>
              <Text size="xs" c="dimmed">
                {t(
                  'admin.content.games.info.section.ad_hint',
                  'Only applies to games that contain A&D or KotH challenges.'
                )}
              </Text>
              <Divider />
              {game && (
                <OverallWeightsSetting
                  value={game.overallWeights}
                  onChange={(overallWeights) => setGame({ ...game, overallWeights })}
                  disabled={disabled}
                  started={overallStarted}
                  locked={overallStarted && !(import.meta.env.DEV && isAdmin && Date.now() < (gameSource?.end ?? 0))}
                />
              )}
              {gameSource && <AdPatchActivitySetting key={numId} gameId={numId} disabled={disabled} />}
              <Paper withBorder p="md" radius="md">
                <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
                  <Stack gap={4}>
                    <Text size="sm" fw={500}>
                      {t('admin.content.games.info.ad_epoch_scoring.label', 'Official epoch scoring')}
                    </Text>
                    <Text size="xs" c="dimmed">
                      {t(
                        'admin.content.games.info.ad_epoch_scoring.description',
                        'Every completed epoch receives the same 100-point ceiling. Scoring starts automatically once at least two accepted teams have every enabled A&D service and every enabled A&D challenge has a prepared exact custom checker.'
                      )}
                    </Text>
                  </Stack>
                  <NumberInput
                    label={t('admin.content.games.info.ad_epoch_ticks.label', 'Epoch length (ticks)')}
                    description={t(
                      'admin.content.games.info.ad_epoch_ticks.description',
                      'Choose 1–64 ticks. Evidence is aggregated first, then every completed epoch receives the same 100-point ceiling.'
                    )}
                    disabled={disabled || adScoringStarted}
                    min={1}
                    max={64}
                    value={game?.adEpochTicks ?? 8}
                    onChange={(e) => {
                      const n = getInputNumber(e)
                      if (!isNaN(n) && game) setGame({ ...game, adEpochTicks: n })
                    }}
                  />
                </SimpleGrid>
                {adScoringStarted && (
                  <Text size="sm" c="dimmed" mt="sm">
                    {t('admin.content.games.info.ad_epoch_scoring.started', {
                      defaultValue:
                        'Official epoch scoring started at round {{round}}. Its epoch length and scoring timing are now locked.',
                      round: game?.adScoringStartRound,
                    })}
                  </Text>
                )}
              </Paper>
              <Paper withBorder p="md" radius="md">
                <Stack gap="sm">
                  <Group justify="space-between" align="flex-start" wrap="wrap">
                    <Stack gap={2}>
                      <Text size="sm" fw={600}>
                        {t('admin.content.games.info.koth_cycle_scoring.label', 'KotH crown-cycle scoring')}
                      </Text>
                      <Text size="xs" c="dimmed">
                        {t(
                          'admin.content.games.info.koth_cycle_scoring.description',
                          'Each hill is reset to the same pristine image several times per epoch. These settings are snapshotted when official KotH scoring starts.'
                        )}
                      </Text>
                    </Stack>
                  </Group>
                  <SimpleGrid cols={{ base: 1, sm: 2, lg: 4 }} spacing="md">
                    <NumberInput
                      label={t('admin.content.games.info.koth_epoch_ticks.label', 'KotH epoch length (ticks)')}
                      description={t(
                        'admin.content.games.info.koth_epoch_ticks.description',
                        'Complete epochs share one fixed 100-point budget. Must be divisible by crown-cycle length.'
                      )}
                      disabled={disabled || kothScoringStarted}
                      min={2}
                      max={64}
                      value={kothEpochTicks}
                      onChange={(value) => {
                        const ticks = getInputNumber(value)
                        if (!isNaN(ticks) && game) setGame({ ...game, kothEpochTicks: ticks })
                      }}
                    />
                    <NumberInput
                      label={t('admin.content.games.info.koth_cycle_ticks.label', 'Crown-cycle length (ticks)')}
                      description={t(
                        'admin.content.games.info.koth_cycle_ticks.description',
                        'The shared container is finalized, destroyed, recreated, and checked at each boundary.'
                      )}
                      disabled={disabled || kothScoringStarted}
                      min={1}
                      max={Math.max(1, Math.floor(kothEpochTicks / 2))}
                      value={kothCycleTicks}
                      onChange={(value) => {
                        const ticks = getInputNumber(value)
                        if (!isNaN(ticks) && game) setGame({ ...game, kothCycleTicks: ticks })
                      }}
                    />
                    <NumberInput
                      label={t('admin.content.games.info.koth_cooldown_ticks.label', 'Champion cooldown (ticks)')}
                      description={t(
                        'admin.content.games.info.koth_cooldown_ticks.description',
                        'Opening opportunity for challengers after readiness. The forced tick is excluded from the champion’s denominator.'
                      )}
                      disabled={disabled || kothScoringStarted}
                      min={0}
                      max={Math.max(0, kothCycleTicks - 1)}
                      value={kothCooldownTicks}
                      onChange={(value) => {
                        const ticks = getInputNumber(value)
                        if (!isNaN(ticks) && game) setGame({ ...game, kothChampionCooldownTicks: ticks })
                      }}
                    />
                    <NumberInput
                      label={t('admin.content.games.info.koth_confirmation_ticks.label', 'Claim confirmation (ticks)')}
                      description={t(
                        'admin.content.games.info.koth_confirmation_ticks.description',
                        'Consecutive scorable Ok verdicts required before acquisition credit is awarded.'
                      )}
                      disabled={disabled || kothScoringStarted}
                      min={1}
                      max={Math.max(1, kothCycleTicks)}
                      value={kothConfirmationTicks}
                      onChange={(value) => {
                        const ticks = getInputNumber(value)
                        if (!isNaN(ticks) && game) setGame({ ...game, kothClaimConfirmationTicks: ticks })
                      }}
                    />
                  </SimpleGrid>
                  {kothCrownShapeError && (
                    <Text size="xs" c="red" role="alert">
                      {kothCrownShapeError}
                    </Text>
                  )}
                  {kothScoringStarted && (
                    <Text size="sm" c="dimmed">
                      {t('admin.content.games.info.koth_cycle_scoring.started', {
                        round: game?.kothScoringStartRound,
                        defaultValue:
                          'Official KotH scoring started at round {{round}}. Formula, roster, epoch, cycle, cooldown, and confirmation settings are immutable.',
                      })}
                    </Text>
                  )}
                </Stack>
              </Paper>
              <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
                <NumberInput
                  label={t('admin.content.games.info.ad_warmup_seconds.label', 'A&D warmup (seconds)')}
                  description={t(
                    'admin.content.games.info.ad_warmup_seconds.description',
                    'Seconds between game start and round 1. Teams use this gap to SSH in + write initial patches (default 1800 = 30 min). Only applies to games with A&D challenges.'
                  )}
                  disabled={disabled}
                  min={0}
                  max={86400}
                  value={game?.adWarmupSeconds ?? 1800}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adWarmupSeconds: n })
                  }}
                />
                <NumberInput
                  label={t(
                    'admin.content.games.info.ad_snapshot_retention_days.label',
                    'A&D snapshot retention (days)'
                  )}
                  description={t(
                    'admin.content.games.info.ad_snapshot_retention_days.description',
                    'How long final Docker-hosted A&D filesystem snapshots stay available after game end. Archives are gzip-compressed and capped at 128 MiB each. Leave empty to keep forever (the default).'
                  )}
                  placeholder={t('admin.content.games.info.ad_snapshot_retention_days.placeholder', '∞ (keep forever)')}
                  disabled={disabled}
                  min={1}
                  max={3650}
                  // Empty input = null = keep snapshots forever (default).
                  value={game?.adSnapshotRetentionDays ?? ''}
                  onChange={(e) => {
                    if (!game) return
                    if (e === '' || e === null || e === undefined) {
                      setGame({ ...game, adSnapshotRetentionDays: null })
                      return
                    }
                    const n = getInputNumber(e)
                    if (!isNaN(n)) setGame({ ...game, adSnapshotRetentionDays: n })
                  }}
                />
              </SimpleGrid>
              <SimpleGrid cols={{ base: 1, sm: 2, lg: 4 }} spacing="md" verticalSpacing="md">
                <NumberInput
                  label={t('admin.content.games.info.ad_tick_seconds.label', 'A&D tick (seconds)')}
                  description={t(
                    'admin.content.games.info.ad_tick_seconds.description',
                    'Length of one scoring tick. Every A&D service in the game shares this — flags rotate and the checker runs once per tick (default 60).'
                  )}
                  disabled={disabled || engineScoringStarted}
                  min={30}
                  max={600}
                  value={game?.adTickSeconds ?? 60}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adTickSeconds: n })
                  }}
                />
                <NumberInput
                  label={t('admin.content.games.info.ad_flag_lifetime_ticks.label', 'A&D flag lifetime (ticks)')}
                  description={t(
                    'admin.content.games.info.ad_flag_lifetime_ticks.description',
                    'How many ticks a planted flag stays submittable — the attack window (default 5).'
                  )}
                  disabled={disabled || adScoringStarted}
                  min={1}
                  max={50}
                  value={game?.adFlagLifetimeTicks ?? 5}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adFlagLifetimeTicks: n })
                  }}
                />
                <NumberInput
                  label={t('admin.content.games.info.ad_reset_cooldown_minutes.label', 'A&D reset cooldown (minutes)')}
                  description={t(
                    'admin.content.games.info.ad_reset_cooldown_minutes.description',
                    "Minimum minutes between a team's container self-resets (default 5). Whether a service can be reset at all is per-challenge."
                  )}
                  disabled={disabled}
                  min={0}
                  max={60}
                  value={game?.adResetCooldownMinutes ?? 5}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adResetCooldownMinutes: n })
                  }}
                />
                <NumberInput
                  label={t('admin.content.games.info.ad_getflag_window_fraction.label', 'A&D getflag jitter window')}
                  description={t(
                    'admin.content.games.info.ad_getflag_window_fraction.description',
                    'Fraction of the tick used for the random SLA-check offset after the grace period (default 0.5). Runtime reserves a complete probe and persistence budget; every service gets an independent offset.'
                  )}
                  disabled={disabled || engineScoringStarted}
                  min={0.05}
                  max={0.9}
                  step={0.05}
                  decimalScale={2}
                  value={game?.adGetflagWindowFraction ?? 0.5}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adGetflagWindowFraction: n })
                  }}
                />
                <NumberInput
                  label={t('admin.content.games.info.ad_min_grace_period_seconds.label', 'A&D min grace period (s)')}
                  description={t(
                    'admin.content.games.info.ad_min_grace_period_seconds.description',
                    "Seconds after each service's immutable flag-delivery receipt before getflag may fire. The value must leave bounded publication, checker, and persistence runway (default 3)."
                  )}
                  disabled={disabled || engineScoringStarted}
                  min={1}
                  max={Math.min(60, Math.max(1, (game?.adTickSeconds ?? 60) - 12))}
                  value={game?.adMinGracePeriodSeconds ?? 3}
                  onChange={(e) => {
                    const n = getInputNumber(e)
                    if (!isNaN(n) && game) setGame({ ...game, adMinGracePeriodSeconds: n })
                  }}
                />
                <Switch
                  mt="md"
                  label={t('admin.content.games.info.ad_allow_snapshot_download.label', 'A&D snapshot download')}
                  description={t(
                    'admin.content.games.info.ad_allow_snapshot_download.description',
                    'Persist each Docker-hosted A&D container filesystem at game end and offer the TAR archive for download. Kubernetes and BYOC services are excluded.'
                  )}
                  disabled={disabled}
                  checked={game?.adAllowSnapshotDownload ?? true}
                  onChange={(e) => game && setGame({ ...game, adAllowSnapshotDownload: e.currentTarget.checked })}
                />
              </SimpleGrid>
            </Stack>
          )}
          {activeSection === 'security' && (
            <Stack gap="md">
              <Title order={2}>{t('admin.event_security.section', 'Event security')}</Title>
              <Text size="sm" c="dimmed">
                {t(
                  'admin.event_security.description',
                  'Every switch is opt-in. Context telemetry never proves cheating by itself, packet payloads and DNS names are not stored, and event/global quotas fail open for gameplay.'
                )}
              </Text>
              <Divider />
              <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
                <Switch
                  disabled={disabled}
                  checked={game?.vpnAccessRequired ?? false}
                  label={t('admin.event_security.vpn_required', 'Require event VPN for player APIs')}
                  description={t(
                    'admin.event_security.vpn_required_description',
                    'Accepted players receive individual WireGuard credentials and must prove tunnel presence during the active event.'
                  )}
                  onChange={(event) =>
                    game &&
                    setGame({
                      ...game,
                      vpnAccessRequired: event.currentTarget.checked,
                      ...(!event.currentTarget.checked
                        ? {
                            vpnBehaviorTelemetryEnabled: false,
                            vpnFlagScanEnabled: false,
                            vpnProviderDnsTelemetryEnabled: false,
                            vpnSourceAsnTelemetryEnabled: false,
                            vpnDeviceSharingTelemetryEnabled: false,
                          }
                        : {}),
                    })
                  }
                />
                <Switch
                  disabled={disabled || !game?.vpnAccessRequired}
                  checked={game?.vpnBehaviorTelemetryEnabled ?? false}
                  label={t('admin.event_security.flow', 'Aggregate VPN flow telemetry')}
                  description={t(
                    'admin.event_security.flow_description',
                    'Five-minute byte, packet, connection, and destination-count buckets; no packet content or destination address is stored.'
                  )}
                  onChange={(event) =>
                    game && setGame({ ...game, vpnBehaviorTelemetryEnabled: event.currentTarget.checked })
                  }
                />
                <Switch
                  disabled={disabled || !game?.vpnAccessRequired}
                  checked={game?.vpnFlagScanEnabled ?? false}
                  label={t('admin.event_security.flag_scan', 'Exact foreign-flag transport matching')}
                  description={t(
                    'admin.event_security.flag_scan_description',
                    'Matches only real platform-issued flags in bounded memory and persists an HMAC, never the flag text.'
                  )}
                  onChange={(event) => game && setGame({ ...game, vpnFlagScanEnabled: event.currentTarget.checked })}
                />
                <Switch
                  disabled={disabled || !game?.vpnAccessRequired}
                  checked={game?.vpnProviderDnsTelemetryEnabled ?? false}
                  label={t('admin.event_security.provider_dns', 'AI/hosting DNS categories')}
                  description={t(
                    'admin.event_security.provider_dns_description',
                    'Counts coarse provider categories only when DNS traffic crosses the event VPN. This is context, not proof of AI use.'
                  )}
                  onChange={(event) =>
                    game && setGame({ ...game, vpnProviderDnsTelemetryEnabled: event.currentTarget.checked })
                  }
                />
                <Switch
                  disabled={disabled || !game?.vpnAccessRequired}
                  checked={game?.vpnSourceAsnTelemetryEnabled ?? false}
                  label={t('admin.event_security.source_network', 'Peer source-network class')}
                  description={t(
                    'admin.event_security.source_network_description',
                    'Stores a keyed endpoint hash plus coarse ISP/VPS/VPN class; never stores the public endpoint.'
                  )}
                  onChange={(event) =>
                    game && setGame({ ...game, vpnSourceAsnTelemetryEnabled: event.currentTarget.checked })
                  }
                />
                <Switch
                  disabled={disabled || !game?.vpnAccessRequired}
                  checked={game?.vpnDeviceSharingTelemetryEnabled ?? false}
                  label={t('admin.event_security.device_sharing', 'Multi-endpoint peer context')}
                  description={t(
                    'admin.event_security.device_sharing_description',
                    'Flags one personal event profile appearing from multiple keyed endpoint identities. It remains zero-score context.'
                  )}
                  onChange={(event) =>
                    game && setGame({ ...game, vpnDeviceSharingTelemetryEnabled: event.currentTarget.checked })
                  }
                />
              </SimpleGrid>
              {vpnPolicyChanged && (
                <Textarea
                  required
                  minRows={2}
                  maxLength={512}
                  label={t('admin.event_security.change_reason', 'Policy change reason')}
                  description={t(
                    'admin.event_security.change_reason_description',
                    'Required for the append-only policy audit (8–512 characters).'
                  )}
                  value={game?.vpnPolicyChangeReason ?? ''}
                  onChange={(event) => game && setGame({ ...game, vpnPolicyChangeReason: event.currentTarget.value })}
                />
              )}
              <Paper withBorder p="md" radius="md">
                <Group justify="space-between" align="flex-start" wrap="wrap">
                  <Stack gap={2} style={{ flex: '1 1 24rem' }}>
                    <Text fw={600}>{t('admin.event_security.variants', 'Deterministic team variants')}</Text>
                    <Text size="xs" c="dimmed">
                      {t(
                        'admin.event_security.variants_description',
                        'Runs each configured generator twice in a network-disabled, resource-limited container and freezes output only when both hashes match.'
                      )}
                    </Text>
                  </Stack>
                  <Button
                    variant="default"
                    loading={generatingVariants}
                    disabled={disabled || generatingVariants}
                    onClick={onGenerateVariants}
                  >
                    {t('admin.event_security.generate_variants', 'Generate missing variants')}
                  </Button>
                </Group>
              </Paper>
              {isAdmin && (
                <Paper withBorder p="md" radius="md">
                  <Stack gap="md">
                    <Stack gap={2}>
                      <Text fw={600}>{t('admin.event_security.operations', 'Investigation and recovery')}</Text>
                      <Text size="xs" c="dimmed">
                        {t(
                          'admin.event_security.operations_description',
                          'Derivation is idempotent. Emergency bypasses are short-lived and append-only audited; they do not disable telemetry collection.'
                        )}
                      </Text>
                    </Stack>
                    <Button
                      variant="default"
                      loading={eventSecurityAction === 'derive'}
                      disabled={disabled || eventSecurityAction !== null}
                      onClick={onDeriveFindings}
                    >
                      {t('admin.event_security.derive_findings', 'Derive bounded context findings')}
                    </Button>
                    <Divider />
                    <SimpleGrid cols={{ base: 1, sm: 2 }} spacing="md">
                      <Textarea
                        minRows={2}
                        maxLength={512}
                        label={t('admin.event_security.override_reason', 'Emergency bypass reason')}
                        value={overrideReason}
                        onChange={(event) => setOverrideReason(event.currentTarget.value)}
                      />
                      <NumberInput
                        min={1}
                        max={60}
                        allowDecimal={false}
                        label={t('admin.event_security.override_minutes', 'Duration (minutes)')}
                        value={overrideMinutes}
                        onChange={setOverrideMinutes}
                      />
                    </SimpleGrid>
                    <Button
                      color="orange"
                      variant="subtle"
                      loading={eventSecurityAction === 'override'}
                      disabled={disabled || eventSecurityAction !== null}
                      onClick={onCreateVpnOverride}
                    >
                      {t('admin.event_security.create_override', 'Create temporary VPN bypass')}
                    </Button>
                    {vpnOverrides
                      .filter((item) => item.active)
                      .map((item) => (
                        <Group key={item.id} justify="space-between" align="flex-start" wrap="wrap">
                          <Stack gap={0} style={{ flex: '1 1 20rem' }}>
                            <Text size="sm" fw={600}>
                              {t('admin.event_security.active_override', 'Active until {{time}}', {
                                time: dayjs(item.expiresAtUtc).format('L LT'),
                              })}
                            </Text>
                            <Text size="xs" c="dimmed">
                              {item.reason}
                            </Text>
                          </Stack>
                          <Button
                            size="xs"
                            color="red"
                            variant="subtle"
                            loading={eventSecurityAction === `revoke:${item.id}`}
                            disabled={disabled || eventSecurityAction !== null}
                            onClick={() => onRevokeVpnOverride(item.id)}
                          >
                            {t('admin.event_security.revoke_override', 'Revoke bypass')}
                          </Button>
                        </Group>
                      ))}
                  </Stack>
                </Paper>
              )}
              {isAdmin && (
                <Paper withBorder p="md" radius="md">
                  <Stack gap="sm">
                    <Text fw={600}>{t('admin.event_security.purge', 'Purge raw event telemetry')}</Text>
                    <Text size="xs" c="dimmed">
                      {t(
                        'admin.event_security.purge_description',
                        'Deletes bounded flow/DNS/network/flag-transport rows for this event. Findings, relationships, reviews, and the purge audit remain.'
                      )}
                    </Text>
                    <Textarea
                      minRows={2}
                      maxLength={512}
                      label={t('admin.event_security.purge_reason', 'Purge reason')}
                      value={purgeReason}
                      onChange={(event) => setPurgeReason(event.currentTarget.value)}
                    />
                    <Button
                      color="red"
                      variant="subtle"
                      loading={eventSecurityAction === 'purge'}
                      disabled={disabled || eventSecurityAction !== null}
                      onClick={() =>
                        modals.openConfirmModal({
                          ...confirmationProps(t, t('admin.event_security.purge_action', 'Purge raw telemetry')),
                          title: t('admin.event_security.purge_confirm_title', 'Purge raw event telemetry?'),
                          children: (
                            <Text size="sm">
                              {t(
                                'admin.event_security.purge_confirm_body',
                                'This cannot be undone. Immutable findings and review history will be retained.'
                              )}
                            </Text>
                          ),
                          confirmProps: { color: 'red' },
                          onConfirm: () => void onPurgeTelemetry(),
                        })
                      }
                    >
                      {t('admin.event_security.purge_action', 'Purge raw telemetry')}
                    </Button>
                  </Stack>
                </Paper>
              )}
            </Stack>
          )}
          {activeSection === 'content' && (
            <Stack gap="sm">
              <Title order={2}>{t('admin.organizer.eventPage')}</Title>
              <Grid>
                <Grid.Col span={{ base: 12, md: 8 }}>
                  <Stack gap="sm">
                    <Textarea
                      label={t('admin.content.games.info.summary.label')}
                      description={t('admin.content.games.info.summary.description')}
                      value={game?.summary ?? ''}
                      w="100%"
                      autosize
                      disabled={disabled}
                      minRows={3}
                      maxRows={6}
                      onChange={(e) => game && setGame({ ...game, summary: e.target.value })}
                    />
                    <Textarea
                      label={t('admin.organizer.description')}
                      description={t('admin.content.markdown_support')}
                      value={game?.content ?? ''}
                      autosize
                      disabled={disabled}
                      minRows={8}
                      maxRows={20}
                      onChange={(e) => game && setGame({ ...game, content: e.target.value })}
                    />
                  </Stack>
                </Grid.Col>
                <Grid.Col span={{ base: 12, md: 4 }}>
                  <Input.Wrapper label={t('admin.content.games.info.poster')}>
                    <Dropzone
                      aria-label={t('admin.content.games.info.poster')}
                      onDrop={(files) => onUpdatePoster(files[0])}
                      onReject={() => {
                        showNotification({
                          color: 'red',
                          title: t('common.error.file_invalid.title'),
                          message: t('common.error.file_invalid.message'),
                          icon: <Icon path={mdiClose} size={1} />,
                        })
                      }}
                      maxSize={3 * 1024 * 1024}
                      accept={IMAGE_MIME_TYPES}
                      disabled={disabled}
                      data-poster={game?.poster || undefined}
                      classNames={{ root: misc.gamePoster }}
                    >
                      <Center className={misc.noPointerEvents}>
                        {game?.poster ? (
                          <Image height="231px" fit="contain" src={game.poster} alt="poster" />
                        ) : (
                          <Center h="231px">
                            <Stack gap={0}>
                              <Text size="xl" inline>
                                {t('common.content.drop_zone.content', {
                                  type: t('common.content.drop_zone.type.poster'),
                                })}
                              </Text>
                              <Text size="sm" c="dimmed" inline mt={7}>
                                {t('common.content.drop_zone.limit')}
                              </Text>
                            </Stack>
                          </Center>
                        )}
                      </Center>
                    </Dropzone>
                  </Input.Wrapper>
                </Grid.Col>
              </Grid>
            </Stack>
          )}
        </Stack>
      </Stack>
      {!dirty ? (
        <Text size="sm" c="dimmed" role="status">
          {t('admin.content.settings.save_bar.saved', 'All changes saved')}
        </Text>
      ) : (
        <Affix position={{ bottom: 16, left: '50%' }} className={classes.saveAffix} withinPortal={false}>
          <Paper radius="md" p="sm" withBorder className={classes.saveBar}>
            <Group gap="md" align="center">
              <Group gap={6} role="status">
                <Box
                  w={8}
                  h={8}
                  style={{
                    borderRadius: '50%',
                    background: 'var(--app-warning-text)',
                  }}
                />
                <Text size="sm" c="dimmed">
                  {t('admin.content.settings.save_bar.unsaved', 'Unsaved changes')}
                </Text>
              </Group>
              <Button
                leftSection={<Icon path={disabled ? mdiDotsHorizontal : mdiContentSaveOutline} size={0.9} />}
                disabled={disabled || timeRangeInvalid || vpnPolicyReasonInvalid || invalidWeights}
                onClick={onUpdateInfo}
              >
                {t('admin.button.save')}
              </Button>
            </Group>
          </Paper>
        </Affix>
      )}
    </WithGameEditTab>
  )
}

export default GameInfoEdit
