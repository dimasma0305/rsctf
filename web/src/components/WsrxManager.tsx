import { ActionIcon, Anchor, Divider, Group, Stack, Switch, Text, TextInput, Tooltip } from '@mantine/core'
import { useDebouncedValue } from '@mantine/hooks'
import { mdiRefresh, mdiTuneVertical } from '@mdi/js'
import { Icon } from '@mdi/react'
import { WsrxState } from '@xdsec/wsrx'
import { FC, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useLocation } from 'react-router'
import { VpnAvailability } from '@Components/VpnAvailability'
import { DefaultWsrxOptions, useWsrx } from '@Components/WsrxProvider'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { eventRequiresWireGuard } from '@Utils/EventConnections'
import { useGame } from '@Hooks/useGame'
import api from '@Api'
import misc from '@Styles/Misc.module.css'

/**
 * WsrxManager component
 *
 * Wsrx's state will be managed by this component.
 */
export const WsrxManager: FC = () => {
  const { wsrxState, wsrxOptions, doWsrxConnect, applyWsrxOptions } = useWsrx()
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const gameId = Number(/^\/games\/(\d+)(?:\/|$)/.exec(pathname)?.[1] ?? 0)
  const { game } = useGame(gameId)

  const [showConfig, setShowConfig] = useState(false)
  const [option, setOption] = useState(wsrxOptions)
  const [debounced] = useDebouncedValue(option, 300)

  useEffect(() => {
    if (debounced.api === wsrxOptions.api && debounced.allowLan === wsrxOptions.allowLan) return

    applyWsrxOptions({ ...debounced, name: wsrxOptions.name })
  }, [applyWsrxOptions, debounced, wsrxOptions])

  return (
    <Stack gap="xs">
      {eventRequiresWireGuard(game) && (
        <StatusAlert tone="info">
          <VpnAvailability>
            <Text size="sm">
              {t(
                'wsrx.event_vpn',
                'This event requires WireGuard. For A&D, open A&D Toolkit → VPN config. WSRX does not replace the event VPN.'
              )}
            </Text>
            <Anchor
              href={game?.vpnAccessRequired ? `/api/game/${gameId}/vpn/config` : api.game.gameAdVpnConfigUrl(gameId)}
              download
            >
              {t('game.button.ad.download_vpn', 'Download .conf')}
            </Anchor>
          </VpnAvailability>
        </StatusAlert>
      )}
      <Group wrap="nowrap" justify="space-between" gap={2}>
        <Stack flex={1} gap={0}>
          <Text size="sm" fw="bold" c={wsrxState === WsrxState.Usable ? 'green' : 'orange'} lineClamp={1} truncate>
            {wsrxState === WsrxState.Usable
              ? t('wsrx.state.usable')
              : wsrxState === WsrxState.Pending
                ? t('wsrx.state.pending')
                : t('wsrx.state.invalid')}
          </Text>
          {wsrxState !== WsrxState.Usable && (
            <Text size="xs" fw="normal">
              <Anchor
                c="dimmed"
                href="https://github.com/XDSEC/WebSocketReflectorX/releases"
                target="_blank"
                rel="noreferrer"
              >
                {t('challenge.content.instance.entry.description.anchor')}
              </Anchor>
            </Text>
          )}
        </Stack>
        <Tooltip label={t('common.button.retry')} withArrow>
          <ActionIcon
            color={ACTION_COLORS.neutral}
            aria-label={t('common.button.retry', 'Retry connection')}
            onClick={doWsrxConnect}
            loading={wsrxState === WsrxState.Pending}
          >
            <Icon path={mdiRefresh} size={1} />
          </ActionIcon>
        </Tooltip>
        <Tooltip label={t('wsrx.button.config')} withArrow>
          <ActionIcon
            color={ACTION_COLORS.neutral}
            aria-label={t('wsrx.button.config', 'Connection settings')}
            aria-expanded={showConfig}
            onClick={() => setShowConfig((prev) => !prev)}
          >
            <Icon path={mdiTuneVertical} size={1} />
          </ActionIcon>
        </Tooltip>
      </Group>
      {showConfig && (
        <>
          <Divider />
          <TextInput
            size="sm"
            flex={1}
            label={t('wsrx.config.api')}
            placeholder={DefaultWsrxOptions.api}
            value={option.api}
            onChange={(e) => setOption({ ...option, api: e.currentTarget.value })}
          />
          <Switch
            size="sm"
            flex={1}
            classNames={{ body: misc.justifyBetween }}
            labelPosition="left"
            label={
              <Text size="sm" fw={500}>
                {t('wsrx.config.allow_lan')}
              </Text>
            }
            checked={option.allowLan}
            onChange={(e) => setOption({ ...option, allowLan: e.currentTarget.checked })}
          />
        </>
      )}
    </Stack>
  )
}
