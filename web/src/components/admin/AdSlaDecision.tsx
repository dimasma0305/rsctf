import { Button, Group, NativeSelect, Stack, Text } from '@mantine/core'
import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { isSlaFault, slaFaults } from '@Utils/AdSlaReview'
import { httpErrorStatus } from '@Utils/HttpError'
import { useServerClockTimeout } from '@Utils/ServerClock'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'
import api, { type AdServiceHistory, type AdServiceScope, type AdSlaFault, type AdSlaPreview } from '@Api'

interface Props {
  scope: AdServiceScope
  round: AdServiceHistory['rounds'][number]
  onFinish: (refresh: boolean) => void
}

export function AdSlaDecision({ scope, round, onFinish }: Props) {
  const { t } = useTranslation()
  const [fault, setFault] = useState<AdSlaFault>()
  const [preview, setPreview] = useState<AdSlaPreview>()
  const [pending, setPending] = useState(false)
  const [retry, setRetry] = useState(false)
  const guard = useRef(false)
  const heading = useRef<HTMLParagraphElement>(null)
  const reason = round.excluded ? 'ReviewReversed' : fault
  useEffect(() => {
    heading.current?.focus()
  }, [preview])
  useServerClockTimeout(() => {
    if (guard.current) return
    setPreview(undefined)
    setRetry(true)
  }, preview?.confirmation.expiresAt)

  const submit = async () => {
    if (!reason || guard.current) return
    guard.current = true
    setPending(true)
    setRetry(false)
    try {
      if (preview) {
        await api.edit.editAdApplySla(scope, preview)
        showSuccessMsg(t('admin.sla.saved'))
        onFinish(true)
      } else {
        const next = await api.edit.editAdPreviewSla(scope, round.number, reason)
        if (next.verdict !== round.verdict || next.checkedAt !== round.checkedAt) {
          onFinish(true)
          showErrorMsg(new Error(t('admin.sla.changed')), t)
          return
        }
        setPreview(next)
      }
    } catch (error) {
      showErrorMsg(error, t)
      // A lost reply may have committed. Read the authoritative history before
      // offering another action. Never replay a confirmation automatically.
      if (preview || [401, 403, 404, 409].includes(httpErrorStatus(error) ?? 0)) onFinish(true)
      else setRetry(true)
    } finally {
      guard.current = false
      setPending(false)
    }
  }

  return (
    <Stack gap="sm">
      <Text ref={heading} tabIndex={-1} fw={600}>
        {t('admin.service_history.round', { number: round.number })} · {t(`admin.service_history.verdict.${round.verdict}`)}
      </Text>
      {preview ? (
        <StatusAlert tone={preview.excluded ? 'warning' : 'info'} role="status">
          <Text fw={600} size="sm">{t(preview.excluded ? 'admin.sla.exclude_effect' : 'admin.sla.restore_effect')}</Text>
          <Text size="sm">{t(`admin.sla.${preview.confirmation.reason}`)}</Text>
          <Text size="sm" mt="xs">{t('admin.sla.impact')}</Text>
        </StatusAlert>
      ) : round.excluded ? (
        <Text size="sm">{t('admin.sla.restore_hint')}</Text>
      ) : (
        <NativeSelect
          label={t('admin.sla.reason')}
          description={t('admin.sla.eligibility')}
          value={fault ?? ''}
          disabled={pending}
          data={[
            { value: '', label: t('admin.sla.choose') },
            ...slaFaults.map(value => ({ value, label: t(`admin.sla.${value}`) })),
          ]}
          onChange={event => {
            const value = event.currentTarget.value
            setFault(isSlaFault(value) ? value : undefined)
          }}
        />
      )}
      {retry && <StatusAlert tone="error">{t('admin.sla.retry')}</StatusAlert>}
      <Group gap="xs">
        <Button variant="default" disabled={pending} onClick={() => onFinish(false)}>
          {t('common.button.cancel')}
        </Button>
        <Button
          color={preview ? (preview.excluded ? 'orange' : 'teal') : undefined}
          variant={preview ? 'filled' : 'default'}
          loading={pending}
          disabled={!reason}
          onClick={() => void submit()}
        >
          {preview ? t(preview.excluded ? 'admin.sla.exclude' : 'admin.sla.restore') : t('admin.sla.preview')}
        </Button>
      </Group>
    </Stack>
  )
}
