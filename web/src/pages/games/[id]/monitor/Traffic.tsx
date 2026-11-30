import {
  ActionIcon,
  Button,
  Center,
  Divider,
  Grid,
  Group,
  Paper,
  rem,
  Stack,
  Text,
  Title,
  Tooltip,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiClose, mdiDeleteForeverOutline, mdiDownloadMultiple } from '@mdi/js'
import { Icon } from '@mdi/react'
import { CSSProperties, FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams, useSearchParams } from 'react-router'
import { ScrollSelect } from '@Components/ScrollSelect'
import { ChallengeItem, FileItem, TeamItem } from '@Components/TrafficItems'
import { WithGameMonitor } from '@Components/WithGameMonitor'
import { FlowInspector } from '@Components/traffic/FlowInspector'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { runDownloadSingleFlight } from '@Utils/DownloadSingleFlight'
import { useLanguage } from '@Utils/I18n'
import { showErrorMsg } from '@Utils/Shared'
import { HunamizeSize } from '@Utils/Shared'
import { tryGetErrorMsg } from '@Utils/Shared'
import { useIsMobile } from '@Utils/ThemeOverride'
import { useTrafficInventory } from '@Hooks/useTrafficInventory'
import api, { ChallengeTrafficModel, FileRecord, TeamTrafficModel } from '@Api'

const challengeTrafficKey = (item: ChallengeTrafficModel) => String(item.id)
const teamTrafficKey = (item: TeamTrafficModel) => String(item.id)
const fileTrafficKey = (item: FileRecord) => item.fileName ?? ''

const trafficArchiveFailure = async (response: Response): Promise<Error> => {
  const fallback = `Traffic archive download failed (${response.status})`
  const body = await response.text().catch(() => '')
  if (!body.trim()) return new Error(fallback)

  try {
    const payload: unknown = JSON.parse(body)
    if (payload && typeof payload === 'object') {
      const title = 'title' in payload ? payload.title : undefined
      const detail = 'detail' in payload ? payload.detail : undefined
      if (typeof title === 'string' && title.trim()) return new Error(title)
      if (typeof detail === 'string' && detail.trim()) return new Error(detail)
    }
  } catch {
    // Plain-text responses are already safe to present through showErrorMsg.
  }
  return new Error(body.trim())
}

const Traffic: FC = () => {
  const { id } = useParams()
  const gameId = parseInt(id ?? '-1')

  const [searchParams, setSearchParams] = useSearchParams()
  const parseInt2 = (raw: string | null): number | null => {
    if (!raw) return null
    const n = Number.parseInt(raw, 10)
    return Number.isFinite(n) ? n : null
  }
  const challengeId = parseInt2(searchParams.get('chal'))
  const participationId = parseInt2(searchParams.get('team'))
  const inspectFilename = searchParams.get('file')

  // Cascading URL writer for the three "navigation" slots. Cascade rules
  // match the plan: changing the upstream slot clears the downstream ones,
  // closing the modal (file → null) wipes the inner inspector state too.
  const setNav = (updates: { chal?: number | null; team?: number | null; file?: string | null }) => {
    setSearchParams(
      (prev) => {
        const out = new URLSearchParams(prev)
        if ('chal' in updates) {
          if (updates.chal != null) out.set('chal', String(updates.chal))
          else out.delete('chal')
          out.delete('team')
          out.delete('file')
          out.delete('port')
        }
        if ('team' in updates) {
          if (updates.team != null) out.set('team', String(updates.team))
          else out.delete('team')
          out.delete('file')
          out.delete('port')
        }
        if ('file' in updates) {
          if (updates.file != null) out.set('file', updates.file)
          else out.delete('file')
          out.delete('port')
          if (updates.file == null) {
            out.delete('regex')
            out.delete('ip')
            out.delete('dir')
            out.delete('flags')
            out.delete('mode')
          }
        }
        return out
      },
      { replace: true }
    )
  }

  const [disabled, setDisabled] = useState(false)
  const [downloadAllBusy, setDownloadAllBusy] = useState(false)
  const downloadAllOwner = useRef(false)
  const downloadAllRequest = useRef<AbortController | null>(null)
  const downloadAllObjectUrl = useRef<string | null>(null)
  const downloadAllUrlRelease = useRef<number | null>(null)
  const theme = useMantineTheme()

  const { t } = useTranslation()
  const { locale } = useLanguage()
  const { colorScheme } = useMantineColorScheme()
  const modals = useModals()
  const isCompact = useIsMobile(1200)

  const {
    items: challengeTraffic,
    error: challengeError,
    isLoading: challengesLoading,
    hasMore: hasMoreChallenges,
    loadMore: loadMoreChallenges,
    reload: mutateChallenges,
  } = useTrafficInventory<ChallengeTrafficModel>(
    gameId > 0 ? `/api/game/games/${gameId}/captures/page` : null,
    challengeTrafficKey
  )
  const {
    items: teamTraffic,
    error: teamError,
    isLoading: teamsLoading,
    hasMore: hasMoreTeams,
    loadMore: loadMoreTeams,
    reload: mutateTeams,
  } = useTrafficInventory<TeamTrafficModel>(
    challengeId ? `/api/game/captures/${challengeId}/page` : null,
    teamTrafficKey
  )
  const {
    items: fileRecords,
    error: filesError,
    isLoading: filesLoading,
    hasMore: hasMoreFiles,
    loadMore: loadMoreFiles,
    reload: mutateTraffic,
  } = useTrafficInventory<FileRecord>(
    challengeId && participationId ? `/api/game/captures/${challengeId}/${participationId}/page` : null,
    fileTrafficKey
  )

  const onDownload = (item: FileRecord) => {
    if (!challengeId || !participationId || !item.fileName) return

    const link = document.createElement('a')
    link.href = `/api/game/captures/${challengeId}/${participationId}/${encodeURIComponent(item.fileName)}`
    link.download = item.fileName
    link.rel = 'noopener noreferrer'
    document.body.append(link)
    link.click()
    link.remove()
  }

  const onDownloadAll = async () => {
    if (!challengeId || !participationId) {
      showNotification({
        color: 'red',
        title: t('common.error.encountered'),
        message: t('game.notification.select_chal_and_part'),
        icon: <Icon path={mdiClose} size={1} />,
      })
      return
    }
    if (downloadAllOwner.current) return
    downloadAllOwner.current = true
    setDownloadAllBusy(true)

    const controller = new AbortController()
    downloadAllRequest.current = controller
    const scopeKey = `traffic-archive:${challengeId}:${participationId}`
    try {
      await runDownloadSingleFlight(scopeKey, async () => {
        const response = await fetch(`/api/game/captures/${challengeId}/${participationId}/all`, {
          credentials: 'same-origin',
          headers: { Accept: 'application/zip' },
          signal: controller.signal,
        })
        if (!response.ok) throw await trafficArchiveFailure(response)

        // blob() settles only after the response body reaches EOF and rejects
        // on an interrupted streamed ZIP, so UI ownership matches the real
        // server admission/response lifetime rather than a guessed timer.
        const archive = await response.blob()
        if (controller.signal.aborted) throw new DOMException('Download cancelled', 'AbortError')

        if (downloadAllUrlRelease.current != null) {
          window.clearTimeout(downloadAllUrlRelease.current)
          downloadAllUrlRelease.current = null
        }
        if (downloadAllObjectUrl.current) window.URL.revokeObjectURL(downloadAllObjectUrl.current)
        const objectUrl = window.URL.createObjectURL(archive)
        downloadAllObjectUrl.current = objectUrl
        const link = document.createElement('a')
        link.hidden = true
        link.href = objectUrl
        link.download = `captures_${challengeId}_${participationId}.zip`
        link.rel = 'noopener noreferrer'
        document.body.append(link)
        link.click()
        link.remove()
        downloadAllUrlRelease.current = window.setTimeout(() => {
          if (downloadAllObjectUrl.current === objectUrl) downloadAllObjectUrl.current = null
          window.URL.revokeObjectURL(objectUrl)
          downloadAllUrlRelease.current = null
        }, 1000)
      })
      showNotification({
        color: 'teal',
        message: t('common.download.success'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (error) {
      if (!(error instanceof DOMException && error.name === 'AbortError')) showErrorMsg(error, t)
    } finally {
      if (downloadAllRequest.current === controller) downloadAllRequest.current = null
      controller.abort()
      downloadAllOwner.current = false
      setDownloadAllBusy(false)
    }
  }

  useEffect(
    () => () => {
      downloadAllRequest.current?.abort()
      if (downloadAllUrlRelease.current != null) window.clearTimeout(downloadAllUrlRelease.current)
      if (downloadAllObjectUrl.current) window.URL.revokeObjectURL(downloadAllObjectUrl.current)
    },
    []
  )

  useEffect(() => () => downloadAllRequest.current?.abort(), [challengeId, participationId])

  const onDelete = async (item: FileRecord) => {
    if (!challengeId || !participationId || !item.fileName) return

    setDisabled(true)

    try {
      await api.game.gameDeleteTeamTraffic(challengeId, participationId, item.fileName)
      showNotification({
        color: 'teal',
        message: t('game.notification.traffic.deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      void mutateTeams()
      void mutateTraffic()
      setDisabled(false)
    }
  }

  const onDeleteAll = async () => {
    if (!challengeId || !participationId) return

    setDisabled(true)

    try {
      await api.game.gameDeleteAllTeamTraffic(challengeId, participationId)
      showNotification({
        color: 'teal',
        message: t('game.notification.traffic.deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      void mutateTraffic()
      void mutateTeams()
      void mutateChallenges()
      setDisabled(false)
    }
  }

  const totalFileSize =
    teamTraffic.find((team) => team.id === participationId)?.size ??
    fileRecords.reduce((acc, cur) => acc + (cur?.size ?? 0), 0)
  const inventoryError = challengeError ?? teamError ?? filesError

  const dividerColor = colorScheme === 'dark' ? theme.colors.dark[4] : theme.colors.gray[4]
  const innerStyle: CSSProperties = isCompact
    ? { borderBottom: `${rem(1)} solid ${dividerColor}`, paddingBottom: 'var(--mantine-spacing-xs)' }
    : { borderRight: `${rem(1)} solid ${dividerColor}` }

  const scrollHeight = isCompact ? 'clamp(10rem, 26vh, 15rem)' : 'calc(100vh - 174px)'
  const fileScrollHeight = isCompact ? 'clamp(14rem, 36vh, 21rem)' : scrollHeight
  const headerHeight = rem(32)

  return (
    <WithGameMonitor isLoading={challengesLoading && challengeTraffic.length === 0}>
      {inventoryError != null && (
        <StatusAlert tone="error" mb="sm" title={t('common.error.encountered')}>
          {tryGetErrorMsg(inventoryError, t)}
        </StatusAlert>
      )}
      {challengeTraffic.length === 0 ? (
        <Center mih={isCompact ? rem(240) : 'calc(100vh - 140px)'}>
          <Stack gap={0}>
            <Title order={2}>{t('game.content.no_traffic.title')}</Title>
            <Text>{t('game.content.no_traffic.comment')}</Text>
          </Stack>
        </Center>
      ) : (
        <Paper shadow="md" p={{ base: 'xs', sm: 'md' }}>
          <Grid gap={isCompact ? 'sm' : 0} h={isCompact ? 'auto' : 'calc(100vh - 142px)'}>
            <Grid.Col span={{ base: 12, lg: 3 }} style={innerStyle}>
              <Group h={headerHeight} pb="3px" px="xs">
                <Text size="md" fw="bold">
                  {t('common.label.challenge')}
                </Text>
              </Group>
              <Divider size="sm" />
              <ScrollSelect
                itemComponent={ChallengeItem}
                items={challengeTraffic}
                selectedId={challengeId}
                onSelect={(id) => setNav({ chal: id })}
                h={scrollHeight}
              />
              {hasMoreChallenges && (
                <Button
                  fullWidth
                  size="xs"
                  variant="subtle"
                  loading={challengesLoading}
                  onClick={() => void loadMoreChallenges()}
                >
                  {t('common.action.load_more', 'Load more')}
                </Button>
              )}
            </Grid.Col>
            <Grid.Col span={{ base: 12, lg: 3 }} style={innerStyle}>
              <Group h={headerHeight} pb="3px" px="xs">
                <Text size="md" fw="bold">
                  {t('common.label.team')}
                </Text>
              </Group>
              <Divider size="sm" />
              <ScrollSelect
                itemComponent={TeamItem}
                items={teamTraffic}
                selectedId={participationId}
                onSelect={(id) => setNav({ team: id })}
                h={scrollHeight}
              />
              {hasMoreTeams && (
                <Button
                  fullWidth
                  size="xs"
                  variant="subtle"
                  loading={teamsLoading}
                  onClick={() => void loadMoreTeams()}
                >
                  {t('common.action.load_more', 'Load more')}
                </Button>
              )}
            </Grid.Col>
            <Grid.Col span={{ base: 12, lg: 6 }}>
              <Group h={headerHeight} pb="3px" px="xs" justify="space-between" wrap="nowrap">
                <Text size="md" fw="bold">
                  {t('game.label.traffic')}
                  <Text span px="md" fw="bold" size="sm" c="dimmed">
                    {HunamizeSize(totalFileSize ?? 0)}
                  </Text>
                </Text>
                <Group justify="right" gap="sm" wrap="nowrap">
                  <Tooltip label={t('game.button.delete.all_traffic')} position="left">
                    <ActionIcon
                      size="md"
                      aria-label={t('game.button.delete.all_traffic', 'Delete all listed traffic')}
                      onClick={() =>
                        modals.openConfirmModal({
                          title: t('game.button.delete.all_traffic'),
                          children: <Text size="sm">{t('game.content.traffic.deleted_all_confirm')}</Text>,
                          onConfirm: onDeleteAll,
                          confirmProps: { color: 'red' },
                        })
                      }
                    >
                      <Icon path={mdiDeleteForeverOutline} size={1} />
                    </ActionIcon>
                  </Tooltip>
                  <Tooltip label={t('game.button.download.all_traffic')} position="left">
                    <ActionIcon
                      size="md"
                      loading={downloadAllBusy}
                      disabled={disabled || downloadAllBusy}
                      aria-busy={downloadAllBusy}
                      aria-label={t('game.button.download.all_traffic', 'Download all listed traffic')}
                      onClick={() => void onDownloadAll()}
                    >
                      <Icon path={mdiDownloadMultiple} size={1} />
                    </ActionIcon>
                  </Tooltip>
                </Group>
              </Group>
              <Divider size="sm" />
              <ScrollSelect
                itemComponent={FileItem}
                itemKey={fileTrafficKey}
                itemComponentProps={{
                  onDownload,
                  onDelete,
                  onInspect: (item: FileRecord) => item.fileName && setNav({ file: item.fileName }),
                  disabled,
                  t,
                  locale,
                }}
                items={fileRecords}
                h={fileScrollHeight}
              />
              {hasMoreFiles && (
                <Button
                  fullWidth
                  size="xs"
                  variant="subtle"
                  loading={filesLoading}
                  onClick={() => void loadMoreFiles()}
                >
                  {t('common.action.load_more', 'Load more')}
                </Button>
              )}
            </Grid.Col>
          </Grid>
        </Paper>
      )}
      <FlowInspector
        challengeId={inspectFilename ? challengeId : null}
        participationId={inspectFilename ? participationId : null}
        filename={inspectFilename}
        onClose={() => setNav({ file: null })}
      />
    </WithGameMonitor>
  )
}

export default Traffic
