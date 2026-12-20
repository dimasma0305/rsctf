import { Text } from '@mantine/core'
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { getServerNowMilliseconds, useServerNow } from '@Utils/ServerClock'

// The event config uses whole minutes. Anchor the relative sample to the
// server's reset timestamp so tabs with different poll phases agree.
export function cooldownDeadline(resetAt: number | null, remaining: number, now: number) {
  const estimate = now + remaining * 1000
  if (!resetAt || resetAt > now) return estimate
  const minutes = Math.round((estimate - resetAt) / 60_000)
  const deadline = resetAt + minutes * 60_000
  return minutes > 0 && Math.abs(deadline - estimate) < 15_000 ? deadline : estimate
}

type Props = { id: string } & (
  | { deployAt: number; resetAt?: never; remaining?: never }
  | { deployAt?: never; resetAt: number | null; remaining: number }
)

export function ServiceCooldown({ id, resetAt, remaining, deployAt }: Props) {
  const { t } = useTranslation()
  const now = useServerNow().valueOf()
  const deadline = useMemo(
    () => deployAt ?? cooldownDeadline(resetAt ?? null, remaining ?? 0, getServerNowMilliseconds()),
    [deployAt, resetAt, remaining]
  )
  const seconds = Math.max(0, Math.ceil((deadline - now) / 1000))
  // A local timer never authorizes a change. Wait for the next service read.
  return (
    <Text id={id} size="sm" role="timer" aria-live="off">
      {seconds === 0
        ? t('game.ad.patch.checking_access', 'Checking availability…')
        : deployAt !== undefined
          ? t('game.ad.patch.deploy_cooldown', 'Next ZIP deployment in {{seconds}}s.', { seconds })
          : t('game.ad.patch.cooldown', 'Next starter reset in {{seconds}}s.', { seconds })}
    </Text>
  )
}
