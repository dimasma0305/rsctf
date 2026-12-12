import { Text } from '@mantine/core'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useConfig } from '@Hooks/useConfig'

/** Older servers omit the capability. Preserve their existing download flow. */
export function VpnAvailability({ children }: { children: ReactNode }) {
  const { config, loading } = useConfig()
  const { t } = useTranslation()
  if (loading) return null
  if (config.adVpnEnabled !== false) return <>{children}</>
  return (
    <Text size="sm" role="status">
      {t('game.vpn_unavailable', 'WireGuard and BYOC setup are unavailable. Ask the organizer to enable the A&D VPN.')}
    </Text>
  )
}
