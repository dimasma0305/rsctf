import { Button, Stack, Text, TextInput } from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiClose } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal, AccessibleModalProps } from '@Components/AccessibleModal'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { collectEncryptedFingerprintIdentity } from '@Utils/FingerprintIdentity'
import { showErrorMsg } from '@Utils/Shared'
import { isValidTeamInviteCode, teamInviteFromInput } from '@Utils/TeamInvite'
import { settleTeamJoinAttempt } from '@Utils/TeamJoinFlow'
import api from '@Api'

interface TeamJoinModalProps extends AccessibleModalProps {
  code: string
  membershipNotice?: string
  onCodeChange: (code: string) => void
  mutate: () => void
  onTeamReady?: () => void
  enableBrowserFingerprint?: boolean
  apiPublicKey?: string | null
}

export const TeamJoinModal: FC<TeamJoinModalProps> = ({
  code,
  membershipNotice,
  onCodeChange,
  mutate,
  onTeamReady,
  enableBrowserFingerprint,
  apiPublicKey,
  ...modalProps
}) => {
  const [joining, setJoining] = useState(false)
  const joinOperationRef = useRef<AbortController | null>(null)
  const openedRef = useRef(modalProps.opened)
  openedRef.current = modalProps.opened
  const { t } = useTranslation()
  const validCode = isValidTeamInviteCode(code)

  useEffect(
    () => () => {
      joinOperationRef.current?.abort()
      joinOperationRef.current = null
    },
    []
  )

  useEffect(() => {
    if (!modalProps.opened) {
      joinOperationRef.current?.abort()
      joinOperationRef.current = null
      setJoining(false)
    }
  }, [modalProps.opened])

  const handleClose = () => {
    if (joinOperationRef.current) return
    modalProps.onClose()
  }

  const onJoinTeam = async () => {
    if (joinOperationRef.current || membershipNotice) return
    if (!validCode) {
      showNotification({
        color: 'red',
        title: t('common.error.encountered'),
        message: t('team.notification.join.wrong_invite_code'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }

    const controller = new AbortController()
    const requestRoute = window.location.pathname + window.location.search
    const isCurrent = () =>
      !controller.signal.aborted &&
      joinOperationRef.current === controller &&
      openedRef.current &&
      window.location.pathname + window.location.search === requestRoute
    joinOperationRef.current = controller
    setJoining(true)
    try {
      await settleTeamJoinAttempt({
        accept: async () => {
          const identity = enableBrowserFingerprint
            ? await (async () => {
                const payload = await collectEncryptedFingerprintIdentity(t, apiPublicKey, controller.signal)
                return {
                  code,
                  ...payload,
                }
              })()
            : { code }
          if (!isCurrent()) return
          await api.team.teamAccept(identity, { signal: controller.signal })
        },
        onAccepted: () => {
          if (!isCurrent()) return
          showNotification({
            color: 'teal',
            title: t('team.notification.join.success'),
            message: t('team.notification.updated'),
            icon: <Icon path={mdiCheck} size={1} />,
          })
          onTeamReady?.()
          mutate()
          onCodeChange('')
          modalProps.onClose()
        },
        onRejected: (error) => {
          if (isCurrent()) showErrorMsg(error, t)
        },
      })
    } finally {
      if (joinOperationRef.current === controller) {
        joinOperationRef.current = null
        if (openedRef.current) setJoining(false)
      }
    }
  }

  return (
    <AccessibleModal
      {...modalProps}
      onClose={handleClose}
      closeOnClickOutside={!joining}
      closeOnEscape={!joining}
      withCloseButton={!joining}
    >
      <Stack
        component="form"
        data-guide="team-join-workflow"
        data-guide-stage={validCode ? 'submit' : 'input'}
        data-guide-interaction-scope
        onSubmit={(event) => {
          event.preventDefault()
          void onJoinTeam()
        }}
      >
        <Text size="sm" role="status">
          {membershipNotice ?? t('team.content.join')}
        </Text>
        <TextInput
          data-guide="team-join-code"
          label={t('team.label.invite_code')}
          description={t(
            'team.content.join_code_hint',
            'Paste the complete invite code from your teammate, then select Join.'
          )}
          type="text"
          placeholder="team:0:01234567890123456789012345678901"
          w="100%"
          value={code}
          disabled={joining || Boolean(membershipNotice)}
          error={code.length > 0 && !validCode ? t('team.notification.join.wrong_invite_code') : undefined}
          styles={{ error: { color: 'var(--app-text-primary)' } }}
          onChange={(event) => onCodeChange(teamInviteFromInput(event.currentTarget.value, window.location.origin))}
        />
        <Button
          type="submit"
          fullWidth
          color={ACTION_COLORS.positive}
          loading={joining}
          disabled={joining || !validCode || Boolean(membershipNotice)}
          data-guide="team-join-submit"
        >
          {t('team.button.join')}
        </Button>
      </Stack>
    </AccessibleModal>
  )
}
