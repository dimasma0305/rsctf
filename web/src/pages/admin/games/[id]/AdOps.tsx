import {
  ActionIcon,
  Badge,
  Button,
  Center,
  Code,
  CopyButton,
  Divider,
  Group,
  HoverCard,
  Indicator,
  List as MList,
  Menu,
  Paper,
  Skeleton,
  ScrollArea,
  SegmentedControl,
  Select,
  Stack,
  Switch,
  Table,
  Text,
  ThemeIcon,
  Title,
  Tooltip,
  UnstyledButton,
} from '@mantine/core'
import { useDebouncedValue } from '@mantine/hooks'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import {
  mdiAlertCircle,
  mdiAlertCircleOutline,
  mdiArrowLeft,
  mdiCheck,
  mdiCheckCircle,
  mdiChevronDown,
  mdiChevronRight,
  mdiClockOutline,
  mdiCloseCircle,
  mdiConsole,
  mdiFileOutline,
  mdiFileTree,
  mdiFolderOutline,
  mdiHelpCircle,
  mdiHistory,
  mdiInformationOutline,
  mdiPauseCircleOutline,
  mdiPlayCircle,
  mdiRefresh,
  mdiRestart,
  mdiSwordCross,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useParams } from 'react-router'
import { AccessibleModal } from '@Components/AccessibleModal'
import { SnapshotDownloadButton } from '@Components/SnapshotDownloadButton'
import { CompetitionMaintenancePanel } from '@Components/admin/CompetitionMaintenancePanel'
import { AdResetHistory } from '@Components/admin/AdResetHistory'
import { AdServiceHistoryDialog } from '@Components/admin/AdServiceHistoryDialog'
import { ContainerExecModal } from '@Components/admin/ContainerExecModal'
import { EventTeamsEmpty } from '@Components/admin/EventTeamsEmpty'
import { KothOpsPanel } from '@Components/admin/KothOpsPanel'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { ByocSourceHistory } from '@Components/competition/ByocSourceHistory'
import { LoadingState } from '@Components/ui/LoadingState'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { filterAdOpsTeams, statusMeta, type AdOpsHealthFilter } from '@Utils/AdOpsPresentation'
import { serviceAddress } from '@Utils/AdServiceAddress'
import { controlJobResultCount, createOperationId, startControlJob, waitForControlJob } from '@Utils/ControlJobs'
import { httpErrorStatus, isRetryableHttpError } from '@Utils/HttpError'
import { RetryableOperationKey } from '@Utils/RetryableOperationKey'
import { useServerNow } from '@Utils/ServerClock'
import { showErrorMsg } from '@Utils/Shared'
import { parseUrlFragment, updateUrlFragment } from '@Utils/UrlFragment'
import { highlight } from '@Utils/marked/ShikiExtension'
import { sanitizeMarkdownHtml } from '@Utils/sanitize'
import { useCompetitionMaintenance } from '@Hooks/useCompetitionMaintenance'
import {
  adminOperatorPolling,
  adminOperatorView,
  useAdminAdState,
  useAdminKothState,
  useAdminOperatorEngines,
  type AdminKothHill,
} from '@Hooks/useGame'
import { useUrlTab } from '@Hooks/useUrlTab'
import { useUser } from '@Hooks/useUser'
import api, {
  AdCheckStatus,
  AdFileBlob,
  AdFileViewModel,
  AdGameStateModel,
  type AdServiceScope,
  AdSnapshotChange,
  AdSnapshotPointModel,
  AdSnapshotTimeDiffModel,
  AdTeamCellModel,
} from '@Api'
import { isPlatformAdmin } from '@Utils/AccountRoles'
import ops from '@Styles/AdOperations.module.css'
import tableClasses from '@Styles/AdOpsTable.module.css'
import misc from '@Styles/Misc.module.css'

// docker diff kind: 0 = modified (C), 1 = added (A), 2 = deleted (D)
const kindMeta = (kind: number): { color: string; label: string } => {
  switch (kind) {
    case 1:
      return { color: 'teal', label: 'A' }
    case 2:
      return { color: 'red', label: 'D' }
    default:
      return { color: 'yellow', label: 'M' }
  }
}

// Statuses an operator can manually override a check verdict to.
const OVERRIDE_STATUSES = [
  { value: AdCheckStatus.Ok, icon: mdiCheckCircle, color: 'teal' },
  { value: AdCheckStatus.Mumble, icon: mdiAlertCircle, color: 'yellow' },
  { value: AdCheckStatus.Offline, icon: mdiCloseCircle, color: 'red' },
  { value: AdCheckStatus.InternalError, icon: mdiHelpCircle, color: 'gray' },
] as const

interface SnapTarget {
  cell: AdTeamCellModel
  teamName: string
  challengeTitle: string
}

// Guess a Shiki language from the file path so content highlights sensibly.
const langFromPath = (p: string): string => {
  const f = p.toLowerCase()
  if (f.endsWith('dockerfile') || f.includes('/dockerfile')) return 'docker'
  const ext = f.includes('.') ? f.slice(f.lastIndexOf('.') + 1) : ''
  const map: Record<string, string> = {
    sh: 'bash',
    bash: 'bash',
    py: 'python',
    js: 'typescript',
    ts: 'typescript',
    json: 'json',
    yml: 'yaml',
    yaml: 'yaml',
    c: 'c',
    h: 'c',
    cpp: 'cpp',
    cc: 'cpp',
    go: 'go',
    rs: 'rust',
    html: 'html',
    htm: 'html',
    css: 'css',
    md: 'markdown',
    sql: 'sql',
    ini: 'ini',
    conf: 'ini',
    cfg: 'ini',
    env: 'dotenv',
    toml: 'toml',
    xml: 'xml',
    java: 'java',
  }
  return map[ext] ?? 'text'
}

// Shiki-highlighted code block. Shiki escapes the code, so the rendered HTML
// is safe even though the content comes from a team's container.
const MAX_HIGHLIGHT_CHARACTERS = 64 * 1024

const ShikiBlock: FC<{ code: string; lang: string }> = ({ code, lang }) => (
  <ScrollArea h={400} type="auto" viewportProps={{ tabIndex: 0, 'aria-label': 'File preview' }}>
    {code.length > MAX_HIGHLIGHT_CHARACTERS ? (
      <Code block style={{ fontSize: 12, whiteSpace: 'pre' }}>
        {code}
      </Code>
    ) : (
      <div
        style={{ fontSize: 12 }}
        // Shiki escapes source text; DOMPurify remains the final sink boundary.
        // eslint-disable-next-line react/no-danger
        dangerouslySetInnerHTML={{ __html: sanitizeMarkdownHtml(highlight(code, lang)) }}
      />
    )}
  </ScrollArea>
)

const forensicsErrorMessage = (error: unknown): string => {
  const status = (error as { response?: { status?: number } })?.response?.status
  if (status === 429 || status === 503) return 'Inspection is busy or timed out. Retry in a moment.'
  if (status === 413) return 'This item is too large to inspect safely.'
  if (status === 400) return 'This path cannot be previewed safely. Use the shell if necessary.'
  return 'Could not read live filesystem evidence.'
}

// ---- changed-files folder tree ----
interface TreeNode {
  name: string
  path: string
  kind?: number // set on leaf files (A/M/D)
  children: Map<string, TreeNode>
}

const buildTree = (changes: AdSnapshotChange[]): TreeNode => {
  const root: TreeNode = { name: '', path: '', children: new Map() }
  for (const ch of changes) {
    const parts = ch.path.split('/').filter(Boolean)
    let node = root
    let acc = ''
    parts.forEach((part, i) => {
      acc += `/${part}`
      let child = node.children.get(part)
      if (!child) {
        child = { name: part, path: acc, children: new Map() }
        node.children.set(part, child)
      }
      if (i === parts.length - 1) child.kind = ch.kind
      node = child
    })
  }
  return root
}

const countFiles = (node: TreeNode): number =>
  node.children.size === 0 ? 1 : [...node.children.values()].reduce((n, c) => n + countFiles(c), 0)

const FileTreeNode: FC<{
  node: TreeNode
  depth: number
  forceOpen: boolean
  collapsed: Set<string>
  onToggle: (path: string) => void
  onSelect: (path: string) => void
}> = ({ node, depth, forceOpen, collapsed, onToggle, onSelect }) => {
  const entries = [...node.children.values()].sort((a, b) => {
    const af = a.children.size === 0
    const bf = b.children.size === 0
    if (af !== bf) return af ? 1 : -1 // folders first
    return a.name.localeCompare(b.name)
  })

  return (
    <>
      {entries.map((child) => {
        const isFile = child.children.size === 0
        if (isFile) {
          const m = kindMeta(child.kind ?? 0)
          return (
            <UnstyledButton
              key={child.path}
              onClick={() => onSelect(child.path)}
              className={tableClasses.touchRow}
              style={{ width: '100%', borderRadius: 4, padding: '1px 4px' }}
            >
              <Group gap={6} wrap="nowrap" style={{ paddingLeft: depth * 14 + 16 }}>
                <Badge size="xs" color={m.color} variant="filled" w={20} p={0}>
                  {m.label}
                </Badge>
                <Icon path={mdiFileOutline} size={0.6} />
                <Text className={misc.ffmono} size="xs" style={{ wordBreak: 'break-all' }}>
                  {child.name}
                </Text>
              </Group>
            </UnstyledButton>
          )
        }
        const open = forceOpen || !collapsed.has(child.path)
        return (
          <div key={child.path}>
            <UnstyledButton
              onClick={() => onToggle(child.path)}
              className={tableClasses.touchRow}
              style={{ width: '100%', borderRadius: 4, padding: '1px 4px' }}
            >
              <Group gap={4} wrap="nowrap" style={{ paddingLeft: depth * 14 }}>
                <Icon path={open ? mdiChevronDown : mdiChevronRight} size={0.7} />
                <Icon path={mdiFolderOutline} size={0.7} />
                <Text size="xs" fw={500}>
                  {child.name}
                </Text>
                <Text size="xs" c="dimmed">
                  ({countFiles(child)})
                </Text>
              </Group>
            </UnstyledButton>
            {open && (
              <FileTreeNode
                node={child}
                depth={depth + 1}
                forceOpen={forceOpen}
                collapsed={collapsed}
                onToggle={onToggle}
                onSelect={onSelect}
              />
            )}
          </div>
        )
      })}
    </>
  )
}

// Drill-down into one changed file: current content (running container),
// baseline content (challenge image), and the unified diff between them.
const FileDetail: FC<{ gameId: number; sid: number; path: string; onBack: () => void }> = ({
  gameId,
  sid,
  path,
  onBack,
}) => {
  const { t } = useTranslation()
  const [loading, setLoading] = useState(true)
  const [data, setData] = useState<AdFileViewModel | null>(null)
  const [view, setView] = useState<'diff' | 'current' | 'original'>('diff')
  const [loadError, setLoadError] = useState<string | null>(null)
  const [retryGeneration, setRetryGeneration] = useState(0)
  const requestGeneration = useRef(0)

  useEffect(() => {
    const controller = new AbortController()
    const generation = ++requestGeneration.current
    setLoading(true)
    setData(null)
    setLoadError(null)
    api.edit
      .editAdFile(gameId, sid, { path }, { signal: controller.signal })
      .then(({ data }) => {
        if (controller.signal.aborted || generation !== requestGeneration.current) return
        setData(data)
        setView(data.unifiedDiff ? 'diff' : data.current ? 'current' : 'original')
      })
      .catch((error: unknown) => {
        if (!controller.signal.aborted && generation === requestGeneration.current)
          setLoadError(forensicsErrorMessage(error))
      })
      .finally(() => {
        if (!controller.signal.aborted && generation === requestGeneration.current) setLoading(false)
      })
    return () => {
      controller.abort()
    }
  }, [gameId, sid, path, retryGeneration])

  const lang = langFromPath(path)

  const renderBlob = (blob: AdFileBlob | null | undefined, emptyMsg: string) => {
    if (!blob)
      return (
        <Text size="sm" c="dimmed">
          {emptyMsg}
        </Text>
      )
    if (blob.binary)
      return (
        <Text size="sm" c="dimmed">
          {t('admin.content.ad_ops.file.binary', {
            n: blob.size,
            defaultValue: 'Binary file — {{n}} bytes (not shown).',
          })}
        </Text>
      )
    return (
      <Stack gap={4}>
        {blob.truncated && (
          <Text size="xs" className={ops.warning}>
            {t('admin.content.ad_ops.file.truncated', 'Showing a bounded preview (truncated).')}
          </Text>
        )}
        <ShikiBlock code={blob.text ?? ''} lang={lang} />
      </Stack>
    )
  }

  const tabs: { value: string; label: string }[] = []
  if (data?.unifiedDiff) tabs.push({ value: 'diff', label: t('admin.content.ad_ops.file.tab_diff', 'Diff') })
  if (data?.current) tabs.push({ value: 'current', label: t('admin.content.ad_ops.file.tab_current', 'Current') })
  if (data?.baseline) tabs.push({ value: 'original', label: t('admin.content.ad_ops.file.tab_original', 'Original') })

  return (
    <Stack gap="sm">
      <Group justify="space-between" wrap="nowrap" gap="sm">
        <Group gap="xs" wrap="nowrap" style={{ minWidth: 0 }}>
          <ActionIcon size="xl" aria-label={t('common.button.back', 'Back to file list')} onClick={onBack}>
            <Icon path={mdiArrowLeft} size={0.9} />
          </ActionIcon>
          <Text className={misc.ffmono} size="sm" fw="bold" style={{ wordBreak: 'break-all' }}>
            {path}
          </Text>
        </Group>
        {tabs.length > 1 && (
          <SegmentedControl
            size="xs"
            aria-label={t('admin.label.ad_ops.file_view', 'File view')}
            data={tabs}
            value={view}
            onChange={(v) => setView(v as 'diff' | 'current' | 'original')}
          />
        )}
      </Group>

      {loading ? (
        <LoadingState height={200} />
      ) : loadError || !data ? (
        <StatusAlert
          tone="warning"
          title={t('admin.content.ad_ops.file.load_failed', 'File preview unavailable')}
          action={
            <Button variant="default" size="xs" onClick={() => setRetryGeneration((value) => value + 1)}>
              {t('common.button.retry', 'Retry')}
            </Button>
          }
        >
          {loadError ?? t('admin.content.ad_ops.file.load_failed', 'Could not read this file.')}
        </StatusAlert>
      ) : view === 'diff' ? (
        data.unifiedDiff ? (
          <ShikiBlock code={data.unifiedDiff} lang="diff" />
        ) : (
          <Text size="sm" c="dimmed">
            {t(
              'admin.content.ad_ops.file.no_diff',
              'No line diff (file too large, binary, or one side missing) — use Current / Original.'
            )}
          </Text>
        )
      ) : view === 'current' ? (
        renderBlob(
          data.current,
          t('admin.content.ad_ops.file.no_current', 'Container not running — current content unavailable.')
        )
      ) : (
        renderBlob(
          data.baseline,
          t('admin.content.ad_ops.file.no_baseline', 'Not in the baseline image (team-added file).')
        )
      )}
    </Stack>
  )
}

// "History" tab: pick two capture points and see which files the team touched
// between them. Capture points accrue (deduped) as AdSnapshotService runs.
const SnapshotHistory: FC<{ gameId: number; sid: number; onSelect: (path: string) => void }> = ({
  gameId,
  sid,
  onSelect,
}) => {
  const { t } = useTranslation()
  const [points, setPoints] = useState<AdSnapshotPointModel[]>([])
  const [loading, setLoading] = useState(true)
  const [fromId, setFromId] = useState<string | null>(null)
  const [toId, setToId] = useState<string | null>(null)
  const [diff, setDiff] = useState<AdSnapshotTimeDiffModel | null>(null)
  const [diffLoading, setDiffLoading] = useState(false)
  const pointsGeneration = useRef(0)
  const diffGeneration = useRef(0)

  useEffect(() => {
    const controller = new AbortController()
    const generation = ++pointsGeneration.current
    setLoading(true)
    api.edit
      .editAdServiceSnapshots(gameId, sid, { signal: controller.signal })
      .then(({ data }) => {
        if (controller.signal.aborted || generation !== pointsGeneration.current) return
        setPoints(data)
        if (data.length >= 2) {
          setFromId(String(data[0].id))
          setToId(String(data[data.length - 1].id))
        }
      })
      .catch(() => undefined)
      .finally(() => {
        if (!controller.signal.aborted && generation === pointsGeneration.current) setLoading(false)
      })
    return () => {
      controller.abort()
    }
  }, [gameId, sid])

  useEffect(() => {
    if (!fromId || !toId) return
    const controller = new AbortController()
    const generation = ++diffGeneration.current
    setDiffLoading(true)
    api.edit
      .editAdSnapshotTimeDiff(
        gameId,
        sid,
        { fromId: Number(fromId), toId: Number(toId) },
        { signal: controller.signal }
      )
      .then(({ data }) => {
        if (!controller.signal.aborted && generation === diffGeneration.current) setDiff(data)
      })
      .catch(() => undefined)
      .finally(() => {
        if (!controller.signal.aborted && generation === diffGeneration.current) setDiffLoading(false)
      })
    return () => {
      controller.abort()
    }
  }, [gameId, sid, fromId, toId])

  if (loading) return <LoadingState height={120} />
  if (points.length < 2)
    return (
      <Text size="sm" c="dimmed">
        {t(
          'admin.content.ad_ops.history.too_few',
          'Not enough capture points yet — snapshots accrue as the team changes files over the game.'
        )}
      </Text>
    )

  const opts = points.map((p) => ({
    value: String(p.id),
    label: `#${p.round} · ${dayjs(p.capturedAt).format('HH:mm:ss')} (${p.fileCount})`,
  }))

  const row = (ch: AdSnapshotChange, color: string, label: string) => (
    <UnstyledButton
      key={`${label}-${ch.path}`}
      onClick={() => onSelect(ch.path)}
      className={tableClasses.touchRow}
      style={{ width: '100%', borderRadius: 4, padding: '1px 4px' }}
    >
      <Group gap={6} wrap="nowrap">
        <Badge size="xs" color={color} variant="filled" w={20} p={0}>
          {label}
        </Badge>
        <Text className={misc.ffmono} size="xs" style={{ wordBreak: 'break-all' }}>
          {ch.path}
        </Text>
      </Group>
    </UnstyledButton>
  )

  return (
    <Stack gap="sm">
      <Group grow wrap="nowrap">
        <Select
          size="xs"
          label={t('admin.content.ad_ops.history.from', 'From')}
          data={opts}
          value={fromId}
          onChange={setFromId}
        />
        <Select
          size="xs"
          label={t('admin.content.ad_ops.history.to', 'To')}
          data={opts}
          value={toId}
          onChange={setToId}
        />
      </Group>
      {diffLoading ? (
        <LoadingState height={120} />
      ) : diff && (diff.added.length > 0 || diff.removed.length > 0) ? (
        <ScrollArea h={280} type="auto" viewportProps={{ tabIndex: 0, 'aria-label': 'Snapshot history' }}>
          <Stack gap={2}>
            {diff.added.map((ch) => row(ch, 'teal', '+'))}
            {diff.removed.map((ch) => row(ch, 'red', '−'))}
          </Stack>
        </ScrollArea>
      ) : (
        <Text size="sm" c="dimmed">
          {t('admin.content.ad_ops.history.no_change', 'No file changes between these two points.')}
        </Text>
      )}
    </Stack>
  )
}

const SnapshotModal: FC<{
  gameId: number
  target: SnapTarget | null
  selectedPath: string | null
  onSelectPath: (path: string | null) => void
  onOpenShell: (guid: string, title: string, inspectorSid?: number) => void
  onClose: () => void
}> = ({ gameId, target, selectedPath, onSelectPath, onOpenShell, onClose }) => {
  const { t } = useTranslation()
  const [loading, setLoading] = useState(false)
  const [changes, setChanges] = useState<AdSnapshotChange[]>([])
  const [live, setLive] = useState(false)
  const [filteredCats, setFilteredCats] = useState<string[]>([])
  const [changesTruncated, setChangesTruncated] = useState(false)
  const [observedChanges, setObservedChanges] = useState(0)
  const [changesError, setChangesError] = useState<string | null>(null)
  const [changesRetry, setChangesRetry] = useState(0)
  const changesGeneration = useRef(0)
  const [fileSearch, setFileSearch] = useState('')
  const [debouncedFileSearch] = useDebouncedValue(fileSearch, 200)
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set())
  const [spawning, setSpawning] = useState(false)
  const [tab, setTab] = useUrlTab('snapshotTab', ['changes', 'history'], 'changes')
  const sid = target?.cell.adTeamServiceId
  const hasSnapshot = !!target?.cell.snapshotAvailable
  const containerGuid = target?.cell.containerGuid

  const toggleFolder = (path: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })

  const openShell = async () => {
    if (!target) return
    const title = `${target.teamName} · ${target.challengeTitle}`
    if (containerGuid) {
      onOpenShell(containerGuid, title) // shell into the live team container
      return
    }
    // No live container → spawn a throwaway inspector from the image.
    setSpawning(true)
    try {
      const { data } = await api.edit.editAdSpawnInspector(gameId, sid!)
      onOpenShell(data.containerGuid, `${title} (inspector)`, sid!)
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setSpawning(false)
    }
  }

  const filtered = debouncedFileSearch
    ? changes.filter((c) => c.path.toLowerCase().includes(debouncedFileSearch.toLowerCase()))
    : changes
  const tree = buildTree(filtered)

  useEffect(() => {
    if (sid === undefined) return
    const controller = new AbortController()
    const generation = ++changesGeneration.current
    setLoading(true)
    setChanges([])
    setLive(false)
    setChangesError(null)
    setChangesTruncated(false)
    setObservedChanges(0)
    api.edit
      .editAdSnapshotChanges(gameId, sid, { signal: controller.signal })
      .then(({ data }) => {
        if (!controller.signal.aborted && generation === changesGeneration.current) {
          setChanges(data.changes ?? [])
          setLive(!!data.live)
          setFilteredCats(data.filteredCategories ?? [])
          setChangesTruncated(!!data.truncated)
          setObservedChanges(data.observedChanges ?? data.changes?.length ?? 0)
        }
      })
      .catch((error: unknown) => {
        if (!controller.signal.aborted && generation === changesGeneration.current)
          setChangesError(forensicsErrorMessage(error))
      })
      .finally(() => {
        if (!controller.signal.aborted && generation === changesGeneration.current) setLoading(false)
      })
    return () => {
      controller.abort()
    }
  }, [gameId, sid, changesRetry])

  const downloadUrl = target ? api.edit.editAdSnapshotUrl(gameId, target.cell.adTeamServiceId) : '#'
  const filename = target
    ? `ad-snapshot-team${target.cell.adTeamServiceId}-challenge${target.cell.challengeId}.tar.gz`
    : 'snapshot.tar.gz'

  return (
    <AccessibleModal
      opened={target !== null}
      onClose={onClose}
      size="xl"
      title={
        target
          ? t('admin.content.ad_ops.snapshot.title', {
              team: target.teamName,
              challenge: target.challengeTitle,
              defaultValue: 'Snapshot — {{team}} · {{challenge}}',
            })
          : ''
      }
    >
      <Stack gap="md">
        <Group justify="space-between" wrap="wrap" gap="sm">
          <Group gap="sm" wrap="nowrap">
            {hasSnapshot && (
              <SnapshotDownloadButton
                url={downloadUrl}
                filename={filename}
                downloadKey={`admin:snapshot:${gameId}:${target.cell.adTeamServiceId}`}
                label={t('admin.button.ad_ops.snapshot.download', 'Download .tar.gz')}
                variant="default"
              />
            )}
            <Tooltip
              label={
                containerGuid
                  ? t('admin.tooltip.ad_ops.shell_live', 'Shell into the running container (their files)')
                  : t(
                      'admin.tooltip.ad_ops.shell_spawn',
                      'No running container — spawn a throwaway inspector from the image'
                    )
              }
              withArrow
              multiline
              w={240}
            >
              <Button loading={spawning} leftSection={<Icon path={mdiConsole} size={0.9} />} onClick={openShell}>
                {containerGuid
                  ? t('admin.button.ad_ops.shell', 'Open shell')
                  : t('admin.button.ad_ops.shell_spawn', 'Spawn inspector')}
              </Button>
            </Tooltip>
          </Group>
          <Group gap={6} wrap="nowrap">
            <Text size="sm" c="dimmed">
              {t('admin.content.ad_ops.snapshot.changed_count', {
                count: observedChanges,
                defaultValue: '{{count}} file(s) changed vs original image',
              })}
            </Text>
            <HoverCard width={360} shadow="md" withArrow position="bottom-end" openDelay={100}>
              <HoverCard.Target>
                <ActionIcon size="xl" aria-label={t('admin.tooltip.ad_ops.filter_info', 'File filter help')}>
                  <Icon path={mdiInformationOutline} size={0.75} />
                </ActionIcon>
              </HoverCard.Target>
              <HoverCard.Dropdown>
                <Stack gap={6}>
                  <Text size="xs" fw={700}>
                    {t('admin.content.ad_ops.snapshot.filter_title', 'What this view shows')}
                  </Text>
                  <Text size="xs" c="teal">
                    {t(
                      'admin.content.ad_ops.snapshot.filter_shown',
                      'Shown (whitelist): files the team added / modified / deleted vs the base image.'
                    )}
                  </Text>
                  <Text size="xs" c="dimmed">
                    {t(
                      'admin.content.ad_ops.snapshot.filter_hidden',
                      'Hidden (blacklist) — runtime/churn paths, so only deliberate changes show:'
                    )}
                  </Text>
                  <MList size="xs" spacing={2}>
                    {(filteredCats.length
                      ? filteredCats
                      : [
                          'flag mount',
                          '/tmp, /run',
                          'logs & caches',
                          '/proc, /sys, /dev',
                          '__pycache__',
                          'ancestor dirs',
                        ]
                    ).map((c) => (
                      <MList.Item key={c}>{c}</MList.Item>
                    ))}
                  </MList>
                  <Text size="xs" className={ops.warning}>
                    {t(
                      'admin.content.ad_ops.snapshot.filter_warn',
                      'A foothold dropped into a hidden path won’t appear here — use the shell to inspect.'
                    )}
                  </Text>
                </Stack>
              </HoverCard.Dropdown>
            </HoverCard>
          </Group>
        </Group>

        {live && (
          <Text size="xs" c="dimmed">
            {t(
              'admin.content.ad_ops.snapshot.live_note',
              'Live diff: files modified since the container started (mtime-based; additions/deletions not distinguished).'
            )}
          </Text>
        )}

        <Divider
          label={
            live
              ? t('admin.content.ad_ops.snapshot.diff_label_live', 'Filesystem changes (live)')
              : t('admin.content.ad_ops.snapshot.diff_label', 'Filesystem changes (docker diff)')
          }
          labelPosition="left"
        />
        {selectedPath ? (
          <FileDetail gameId={gameId} sid={sid!} path={selectedPath} onBack={() => onSelectPath(null)} />
        ) : (
          <>
            <SegmentedControl
              size="xs"
              aria-label={t('admin.label.ad_ops.snapshot_view', 'Snapshot view')}
              styles={{ label: { whiteSpace: 'normal' } }}
              value={tab}
              onChange={setTab}
              data={[
                { value: 'changes', label: t('admin.content.ad_ops.snapshot.tab_changes', 'Current changes') },
                {
                  value: 'history',
                  label: t('admin.content.ad_ops.snapshot.tab_history', 'History (compare over time)'),
                },
              ]}
            />
            {tab === 'history' ? (
              sid != null ? (
                <SnapshotHistory gameId={gameId} sid={sid} onSelect={onSelectPath} />
              ) : null
            ) : loading ? (
              <LoadingState height={120} />
            ) : changesError ? (
              <StatusAlert
                tone="warning"
                title={t('admin.content.ad_ops.snapshot.load_failed', 'Changes unavailable')}
                action={
                  <Button variant="default" size="xs" onClick={() => setChangesRetry((value) => value + 1)}>
                    {t('common.button.retry', 'Retry')}
                  </Button>
                }
              >
                {changesError}
              </StatusAlert>
            ) : changes.length === 0 ? (
              <Text size="sm" c="dimmed">
                {t(
                  'admin.content.ad_ops.snapshot.no_changes',
                  'No filesystem changes were recorded (snapshot may predate diff capture, or nothing changed).'
                )}
              </Text>
            ) : (
              <>
                {changesTruncated && (
                  <StatusAlert tone="warning" title={t('admin.content.ad_ops.snapshot.bounded', 'Bounded result')}>
                    {t(
                      'admin.content.ad_ops.snapshot.bounded_detail',
                      'The container reported {{observed}} changes. Only a safe bounded subset is shown; narrow the investigation with the shell if needed.',
                      { observed: observedChanges }
                    )}
                  </StatusAlert>
                )}
                <SearchInput
                  size="xs"
                  label={t('admin.placeholder.ad_ops.search_file', 'Filter files')}
                  placeholder={t('admin.placeholder.ad_ops.search_file', 'Filter files…')}
                  value={fileSearch}
                  onChange={setFileSearch}
                />
                <ScrollArea h={320} type="auto" viewportProps={{ tabIndex: 0, 'aria-label': 'Changed files' }}>
                  {filtered.length === 0 ? (
                    <Text size="sm" c="dimmed">
                      {t('admin.content.ad_ops.snapshot.no_match', 'No files match the filter.')}
                    </Text>
                  ) : (
                    <FileTreeNode
                      node={tree}
                      depth={0}
                      forceOpen={debouncedFileSearch !== ''}
                      collapsed={collapsed}
                      onToggle={toggleFolder}
                      onSelect={onSelectPath}
                    />
                  )}
                </ScrollArea>
                <Text size="xs" c="dimmed">
                  {t(
                    'admin.content.ad_ops.snapshot.click_hint',
                    'Click a file to view its content and diff vs the original image.'
                  )}
                </Text>
              </>
            )}
          </>
        )}
      </Stack>
    </AccessibleModal>
  )
}

// One health-summary chip: an icon + count for a single status, dimmed when zero.
const HealthChip: FC<{ icon: string; color: string; count: number; label: string }> = ({
  icon,
  color,
  count,
  label,
}) => (
  <Tooltip label={label} withArrow>
    <Group gap={6} align="center" wrap="nowrap" className={ops.health}>
      <ThemeIcon size="sm" radius="xl" variant="light" color={color}>
        <Icon path={icon} size={0.62} />
      </ThemeIcon>
      <Text fw={700} size="sm">
        {count}
      </Text>
      <Text size="xs">{label}</Text>
    </Group>
  </Tooltip>
)

const AdOps: FC = () => {
  const { user } = useUser()
  const { id } = useParams()
  const numId = parseInt(id ?? '-1', 10)
  const { data: maintenance } = useCompetitionMaintenance(numId)
  const { t } = useTranslation()
  const modals = useModals()
  const [busy, setBusy] = useState(false)
  const [launchFailure, setLaunchFailure] = useState<{ gameId: number; launched: number; failures: number } | null>(null)
  const [pendingHillStates, setPendingHillStates] = useState<Map<number, boolean>>(new Map())
  const [pendingScoringPaused, setPendingScoringPaused] = useState<boolean | null>(null)
  const resetJobsRef = useRef(new Map<number, Promise<void>>())
  const resetAbortRef = useRef(new Map<number, AbortController>())
  const [resettingServices, setResettingServices] = useState<Set<number>>(new Set())
  const [history, setHistory] = useState<(AdServiceScope & { label: string }) | null>(null)
  const historyTrigger = useRef<HTMLButtonElement | null>(null)
  const hillCommandRef = useRef(new Map<number, Promise<void>>())
  const scoringCommandRef = useRef<Promise<void> | null>(null)
  const ensureJobRef = useRef<Promise<void> | null>(null)
  const ensureAbortRef = useRef(new AbortController())
  const ensureContainersKey = useRef<{ gameId: number; owner: RetryableOperationKey } | null>(null)
  if (ensureContainersKey.current?.gameId !== numId) {
    ensureContainersKey.current = {
      gameId: numId,
      owner: new RetryableOperationKey(undefined, `rsctf:ad-ensure-containers:${numId}`),
    }
  }
  useEffect(() => () => ensureAbortRef.current.abort(), [])
  useEffect(() => {
    const owner = ensureContainersKey.current?.owner
    return () => owner?.release()
  }, [numId])
  // Which side of the console is showing. A&D vs KotH challenges are disjoint
  // sets in a game; the switch only appears when both exist (see showViewSwitch).
  const [view, setView] = useUrlTab('view', ['ad', 'koth'], 'ad')
  const now = useServerNow()
  const { engineMetadata, error: engineError, mutate: mutateEngines } = useAdminOperatorEngines(numId)
  const activeView = adminOperatorView(view, engineMetadata)
  const polling = adminOperatorPolling(engineMetadata, now.valueOf())
  const fetchAd = engineMetadata?.hasAttackDefense === true && activeView === 'ad'
  const fetchKoth = engineMetadata?.hasKoth === true && activeView === 'koth'
  const { adminAdState: state, error, mutate } = useAdminAdState(numId, fetchAd, polling)
  const { adminKothState: koth, error: kothError, mutate: mutateKoth } = useAdminKothState(numId, fetchKoth, polling)
  // inspectorSid set ⇒ a throwaway inspector container we must destroy on close.
  const [execTarget, setExecTarget] = useState<{
    guid: string
    title: string
    inspectorSid?: number
  } | null>(null)

  const openShell = (guid: string, title: string, inspectorSid?: number) => setExecTarget({ guid, title, inspectorSid })

  const closeShell = () => {
    if (execTarget?.inspectorSid != null)
      api.edit.editAdDestroyInspector(numId, execTarget.inspectorSid, execTarget.guid).catch(() => undefined)
    setExecTarget(null)
  }

  // The inspect-snapshot modal + selected file live in the URL hash, so they're
  // deep-linkable and the browser Back button steps file → snapshot → closed:
  //   #snapshot=<adTeamServiceId>            → modal open for that service
  //   #snapshot=<id>&file=<urlencoded path>  → + that file's content/diff
  const location = useLocation()
  const navigate = useNavigate()
  const hashParams = parseUrlFragment(location.hash).params
  const rawSnap = hashParams.get('snapshot')
  const snapSid = rawSnap !== null && rawSnap !== '' ? parseInt(rawSnap, 10) : null
  const selectedPath = hashParams.get('file') // URLSearchParams already decodes it

  const setHash = (changes: Record<string, string | null>) =>
    navigate(
      { pathname: location.pathname, search: location.search, hash: updateUrlFragment(location.hash, changes) },
      { preventScrollReset: true, state: location.state }
    )
  const openSnapshot = (cell: AdTeamCellModel) => setHash({ snapshot: String(cell.adTeamServiceId), file: null })
  const closeSnapshot = () => setHash({ snapshot: null, file: null })
  const selectFile = (path: string | null) =>
    setHash({ snapshot: snapSid == null ? null : String(snapSid), file: snapSid == null ? null : path })

  // Rebuild the modal's target from the service id in the hash.
  const snapTarget = useMemo<SnapTarget | null>(() => {
    if (snapSid == null || Number.isNaN(snapSid) || !state) return null
    for (const team of state.teams ?? []) {
      const cell = (team.services ?? []).find((s) => s.adTeamServiceId === snapSid)
      if (cell) {
        const title = (state.challenges ?? []).find((c) => c.challengeId === cell.challengeId)?.title ?? ''
        return { cell, teamName: team.teamName, challengeTitle: title }
      }
    }
    return null
  }, [snapSid, state])
  const [search, setSearch] = useState('')
  const [challengeFilter, setChallengeFilter] = useState('')
  const [healthFilter, setHealthFilter] = useState<AdOpsHealthFilter>('')
  const [showFlags, setShowFlags] = useState(false)
  const [debouncedSearch] = useDebouncedValue(search, 200)

  const hasAd = engineMetadata?.hasAttackDefense === true
  const hasKoth = engineMetadata?.hasKoth === true
  const showViewSwitch = hasAd && hasKoth
  const showKoth = hasKoth && activeView === 'koth'
  const isLoading =
    (!engineMetadata && !engineError) ||
    (fetchAd && !state && !error) ||
    (fetchKoth && koth === undefined && !kothError)

  const toggleHill = async (hill: AdminKothHill) => {
    const active = hillCommandRef.current.get(hill.challengeId)
    if (active) return active
    const desiredEnabled = !hill.isEnabled
    const command = (async () => {
      setPendingHillStates((current) => new Map(current).set(hill.challengeId, desiredEnabled))
      try {
        await api.edit.editAdToggleChallenge(numId, hill.challengeId, {
          enabled: desiredEnabled,
          revision: hill.controlRevision,
        })
        await mutateKoth()
      } catch (e) {
        await mutateKoth()
        showErrorMsg(e, t)
      } finally {
        setPendingHillStates((current) => {
          const next = new Map(current)
          next.delete(hill.challengeId)
          return next
        })
        hillCommandRef.current.delete(hill.challengeId)
      }
    })()
    hillCommandRef.current.set(hill.challengeId, command)
    return command
  }

  const ensureContainers = async () => {
    if (ensureJobRef.current) return ensureJobRef.current
    const operationOwner = ensureContainersKey.current!.owner
    const operationId = operationOwner.claim()
    const task = (async () => {
      setBusy(true)
      setLaunchFailure(null)
      try {
        let job
        try {
          job = (await api.edit.editAdEnsureContainers(numId, operationId)).data
        } catch (startError) {
          if (httpErrorStatus(startError) === 409) throw startError
          try {
            job = (await api.eventSecurity.getControlJobByOperation(operationId)).data
          } catch {
            throw startError
          }
        }
        const completed = await waitForControlJob(job, ensureAbortRef.current.signal)
        operationOwner.complete(operationId)
        const launched = controlJobResultCount(completed, 'launched')
        const failures = controlJobResultCount(completed, 'failures')
        if (failures > 0) {
          setLaunchFailure({ gameId: numId, launched, failures })
        } else {
          showNotification({
            color: 'teal',
            icon: <Icon path={mdiCheck} size={1} />,
            title: t('admin.notification.ad_ops.ensure.completed'),
            message: launched > 0
              ? t('admin.notification.ad_ops.ensure.launched', { count: launched })
              : t('admin.notification.ad_ops.ensure.unchanged'),
          })
        }
        await Promise.all([mutate(), mutateKoth()])
      } catch (e) {
        if (httpErrorStatus(e) === 409) operationOwner.complete(operationId)
        if (!(e instanceof DOMException && e.name === 'AbortError')) showErrorMsg(e, t)
      } finally {
        setBusy(false)
        ensureJobRef.current = null
      }
    })()
    ensureJobRef.current = task
    return task
  }

  // Reset = destroy the running container and recreate it from the challenge
  // base image. This WIPES the team's filesystem changes (including any patches)
  // — there is no in-place restart on Kubernetes — so confirm before firing.
  const resetCell = (cell: AdTeamCellModel) => {
    modals.openConfirmModal({
      title: t('admin.content.ad_ops.reset_confirm.title', 'Reset container to base image?'),
      closeButtonProps: { 'aria-label': t('common.button.close', 'Close') },
      children: (
        <Text size="sm">
          {t(
            'admin.content.ad_ops.reset_confirm.message',
            "Destroys the running container and recreates it from the challenge image. The team's current " +
              "filesystem changes — including any patches — are wiped, and a fresh flag is delivered. This can't be undone."
          )}
        </Text>
      ),
      labels: {
        confirm: t('admin.content.ad_ops.reset_confirm.ok', 'Reset to base image'),
        cancel: t('admin.content.ad_ops.reset_confirm.cancel', 'Cancel'),
      },
      confirmProps: { color: 'red' },
      onConfirm: () => {
        if (resetJobsRef.current.has(cell.adTeamServiceId)) return
        const operationId = createOperationId()
        const controller = new AbortController()
        resetAbortRef.current.set(cell.adTeamServiceId, controller)
        setResettingServices((current) => new Set(current).add(cell.adTeamServiceId))
        const request = (async () => {
          try {
            const job = await startControlJob(
              operationId,
              () => api.edit.editAdForceRestart(numId, cell.adTeamServiceId, operationId, { signal: controller.signal }),
              controller.signal
            )
            await waitForControlJob(job, controller.signal)
            showNotification({
              color: 'teal',
              icon: <Icon path={mdiRestart} size={1} />,
              title: t('admin.reset_jobs.complete'),
              message: t('admin.reset_jobs.receipt', { id: job.id.slice(0, 8) }),
            })
            await mutate()
          } catch (e) {
            if (!(e instanceof DOMException && e.name === 'AbortError')) showErrorMsg(e, t)
          } finally {
            resetJobsRef.current.delete(cell.adTeamServiceId)
            resetAbortRef.current.delete(cell.adTeamServiceId)
            setResettingServices((current) => {
              const next = new Set(current)
              next.delete(cell.adTeamServiceId)
              return next
            })
          }
        })()
        resetJobsRef.current.set(cell.adTeamServiceId, request)
      },
    })
  }

  useEffect(
    () => () => {
      resetAbortRef.current.forEach((controller) => controller.abort())
      resetAbortRef.current.clear()
    },
    []
  )

  const toggleScoringPause = async () => {
    if (scoringCommandRef.current) return scoringCommandRef.current
    const snapshot = showKoth ? koth : state
    if (!snapshot) return
    const desiredPaused = !snapshot.scoringPaused
    const command = (async () => {
      setBusy(true)
      setPendingScoringPaused(desiredPaused)
      try {
        const { data } = await api.edit.editAdToggleScoringPause(numId, {
          paused: desiredPaused,
          revision: snapshot.controlRevision,
        })
        showNotification({
          color: data.scoringPaused ? 'orange' : 'teal',
          icon: <Icon path={data.scoringPaused ? mdiPauseCircleOutline : mdiCheck} size={1} />,
          message: data.scoringPaused
            ? t('admin.notification.ad_ops.scoring_paused', 'Scoring paused — rounds + checks frozen.')
            : t('admin.notification.ad_ops.scoring_resumed', 'Scoring resumed.'),
        })
        await Promise.all([mutate(), mutateKoth()])
      } catch (e) {
        await Promise.all([mutate(), mutateKoth()])
        showErrorMsg(e, t)
      } finally {
        setBusy(false)
        setPendingScoringPaused(null)
        scoringCommandRef.current = null
      }
    })()
    scoringCommandRef.current = command
    return command
  }

  const overrideCheck = async (checkId: number, newStatus: AdCheckStatus) => {
    try {
      await api.edit.editAdOverrideCheck(numId, checkId, { newStatus })
      showNotification({
        color: 'teal',
        icon: <Icon path={mdiCheck} size={1} />,
        message: t('admin.notification.ad_ops.check_overridden', {
          status: newStatus,
          defaultValue: 'Check overridden to {{status}}.',
        }),
      })
      mutate()
    } catch (e) {
      showErrorMsg(e, t)
    }
  }

  if (isLoading) {
    return (
      <WithGameEditTab>
        <Stack role="status" aria-label={t('admin.operations.loading')} data-ad-loading>
          <Skeleton h={150} animate={false} radius="md" />
          <Skeleton h={320} animate={false} radius="md" />
        </Stack>
      </WithGameEditTab>
    )
  }

  // A transient fetch error must not masquerade as "no challenges". Only the
  // selected engine is mounted, so an inactive engine cannot fail this view.
  const viewError = showKoth ? kothError : error
  if (
    (engineError && (!engineMetadata || !isRetryableHttpError(engineError))) ||
    (viewError && (!(showKoth ? koth : state) || !isRetryableHttpError(viewError)))
  ) {
    return (
      <WithGameEditTab>
        <Center className={ops.empty} role="alert" data-ad-error>
          <Stack align="center" gap="sm">
            <Icon path={mdiAlertCircleOutline} size={2.5} color="var(--mantine-color-red-6)" />
            <Text fw="bold" c="dimmed">
              {t('admin.content.ad_ops.load_error', 'Could not load the operator console.')}
            </Text>
            <Button
              variant="default"
              leftSection={<Icon path={mdiRefresh} size={0.9} />}
              onClick={() => {
                mutateEngines()
                mutate()
                mutateKoth()
              }}
            >
              {t('admin.button.ad_ops.retry', 'Retry')}
            </Button>
          </Stack>
        </Center>
      </WithGameEditTab>
    )
  }

  if (!hasAd && !hasKoth) {
    return (
      <WithGameEditTab>
        <Center className={ops.empty}>
          <Stack align="center" gap="xs">
            <Icon path={mdiSwordCross} size={2.5} color="var(--mantine-color-dimmed)" />
            <Text fw="bold" c="dimmed">
              {t('admin.content.ad_ops.empty.title', 'No A&D or KotH challenges in this game')}
            </Text>
            <Text size="sm" c="dimmed">
              {t(
                'admin.content.ad_ops.empty.description',
                'Add a challenge with type Attack & Defense or King of the Hill to use this console.'
              )}
            </Text>
            <Button component={Link} to={`/admin/games/${numId}/challenges`}>
              {t('admin.readiness.actions.challenges')}
            </Button>
          </Stack>
        </Center>
      </WithGameEditTab>
    )
  }

  const adState: AdGameStateModel = state ?? {
    currentRound: null,
    roundStartedAt: null,
    roundEndsAt: null,
    scoringPaused: false,
    controlRevision: 1,
    scoringPausedAt: null,
    challenges: [],
    teams: [],
  }

  // While paused, freeze the countdown at the pause instant — the round isn't
  // burning time (resume shifts its end forward), so the timer must stop too.
  const scoringPaused = showKoth ? (koth?.scoringPaused ?? false) : adState.scoringPaused
  const displayedScoringPaused = pendingScoringPaused ?? scoringPaused
  const scoringPausedAt = showKoth ? koth?.scoringPausedAt : adState.scoringPausedAt
  const currentRound = showKoth ? koth?.latestRound : adState.currentRound
  const roundEndsAt = showKoth ? koth?.currentRoundEndsAt : adState.roundEndsAt
  const timerRef = scoringPaused && scoringPausedAt ? dayjs(scoringPausedAt) : now
  const roundEndsIn = roundEndsAt ? Math.max(0, dayjs(roundEndsAt).diff(timerRef, 'second')) : null
  const eventEnded = engineMetadata != null && now.valueOf() >= engineMetadata.end
  const eventUpcoming = engineMetadata != null && now.valueOf() < engineMetadata.start
  const warmingUp = !showKoth && !eventEnded && !eventUpcoming && !scoringPaused &&
    currentRound != null && adState.startRound === null
  const needsTeams = warmingUp && adState.teams.length < (adState.practiceMode ? 1 : 2)
  const phaseLabel = eventEnded
    ? t('admin.ad_console.ended')
    : eventUpcoming
      ? t('admin.ad_console.upcoming')
      : scoringPaused
        ? t('admin.content.ad_ops.scoring_paused', 'Scoring paused')
        : currentRound == null
          ? t('admin.ad_console.awaiting')
          : warmingUp
            ? t('game.content.scoreboard.ad.epoch.awaiting_roster', 'Warmup')
            : t('admin.content.ad_ops.live', 'Live')
  // Aggregate every (team × challenge) cell into a fleet-wide health summary.
  const checkingLabel = t('admin.ad_console.checking', 'Checking…')
  const adminResetLabel = t('admin.reset_jobs.exempt', 'SLA exempt')
  const counts = { Ok: 0, Mumble: 0, Offline: 0, InternalError: 0, Checking: 0, AdminReset: 0, unchecked: 0 }
  adState.teams.forEach((r) =>
    r.services.forEach((c) => {
      const k = c.lastCheckStatus
      if (k === 'Ok' || k === 'Mumble' || k === 'Offline' || k === 'InternalError' || k === 'Checking' || k === 'AdminReset') counts[k]++
      else counts.unchecked++
    })
  )

  const enabledChallenges = adState.challenges.filter((c) => c.isEnabled).length
  const visibleChallenges = adState.challenges.filter(
    (c) => !challengeFilter || String(c.challengeId) === challengeFilter
  )
  const visibleTeams = filterAdOpsTeams(
    adState.teams,
    visibleChallenges.map((c) => c.challengeId),
    debouncedSearch,
    healthFilter
  )

  // KotH equivalents for the header stats when the KotH view is active. Health
  // is per-hill (one shared box), not per-(team × challenge).
  const kothHills = koth?.hills ?? []
  const kothEnabledHills = kothHills.filter((h) => h.isEnabled).length
  const kothCounts = { Ok: 0, Mumble: 0, Offline: 0, InternalError: 0, unchecked: 0 }
  kothHills.forEach((h) => {
    const k = h.lastCheckStatus
    if (k === 'Ok' || k === 'Mumble' || k === 'Offline' || k === 'InternalError') kothCounts[k]++
    else kothCounts.unchecked++
  })
  // View-aware header values (A&D grid vs KotH hills).
  const headerCounts = showKoth ? kothCounts : counts
  const headerEnabled = showKoth ? kothEnabledHills : enabledChallenges
  const headerTotal = showKoth ? kothHills.length : adState.challenges.length
  const tickSeconds = showKoth ? (koth?.tickSeconds ?? 60) : (adState.challenges[0]?.tickSeconds ?? 60)

  return (
    <WithGameEditTab>
      <SnapshotModal
        gameId={numId}
        target={snapTarget}
        selectedPath={selectedPath}
        onSelectPath={selectFile}
        onOpenShell={openShell}
        onClose={closeSnapshot}
      />
      {history && history.gameId === numId && state && !showKoth && (
        <AdServiceHistoryDialog
          {...history}
          onClose={() => {
            setHistory(null)
            const trigger = historyTrigger.current
            historyTrigger.current = null
            requestAnimationFrame(() => trigger?.focus())
          }}
        />
      )}
      <ContainerExecModal
        containerGuid={execTarget?.guid ?? null}
        containerTitle={execTarget?.title}
        scopedGameId={numId}
        opened={execTarget != null}
        onClose={closeShell}
      />
      <Stack gap="md" className={ops.workspace} data-ad-workspace>
        {showKoth && (koth?.excludedHills?.length ?? 0) > 0 && (
          <StatusAlert
            tone="warning"
            styles={{ title: { color: 'var(--mantine-color-text)' } }}
            title={t('admin.ad_console.excluded_hills', 'Hills excluded from scoring')}
          >
            <Text size="sm">
              {t(
                'admin.ad_console.excluded_hills_help',
                'These hills were not ready when scoring started. Repairing them does not add them to this competition’s frozen scoring set.'
              )}
            </Text>
            {koth?.excludedHills?.map((hill) => (
              <Text size="sm" key={hill.challengeId}>
                #{hill.challengeId}:{' '}
                {hill.reasons.map((reason) => t(`admin.ad_console.exclusion_${reason}`, reason)).join(', ')}
              </Text>
            ))}
          </StatusAlert>
        )}
        {!eventEnded && !eventUpcoming && <CompetitionMaintenancePanel key={numId} gameId={numId} />}
        <Group justify="space-between" align="center" className={ops.toolbar}>
          <Group gap="sm" wrap="wrap">
            <Text fw={700}>{t('admin.ad_console.title')}</Text>
            <Badge variant="light" color={eventEnded || eventUpcoming ? 'gray' : scoringPaused || warmingUp ? 'orange' : 'teal'}>
              {phaseLabel}
            </Badge>
          </Group>
          {showViewSwitch && (
            <SegmentedControl
              aria-label={t('admin.label.ad_ops.game_mode', 'Game mode')}
              value={showKoth ? 'koth' : 'ad'}
              onChange={setView}
              data={[
                { value: 'ad', label: t('admin.content.ad_ops.view_ad', 'A&D') },
                { value: 'koth', label: t('admin.content.ad_ops.view_koth', 'KotH') },
              ]}
            />
          )}
        </Group>
        {warmingUp && (
          <StatusAlert tone="warning">
            {needsTeams
              ? t('admin.ad_console.warmup_teams', {
                  defaultValue: 'Services are running. Scoring needs {{required}} approved teams. Currently approved: {{approved}}.',
                  required: adState.practiceMode ? 1 : 2,
                  approved: adState.teams.length,
                })
              : t('admin.ad_console.warmup_checks', 'No points count yet. Check the service roster and checker readiness.')}
          </StatusAlert>
        )}
        {(engineError || viewError) && (
          <StatusAlert tone="warning" title={t('admin.ad_console.stale')}>
            {t('admin.ad_console.stale_hint')}
          </StatusAlert>
        )}
        <Paper p="md" withBorder className={ops.surface}>
          <Stack gap="md">
            <div className={ops.summary}>
              <div>
                <Text className={ops.label}>{t('admin.content.ad_ops.current_round', 'Round')}</Text>
                <Text className={ops.value}>{currentRound ?? '—'}</Text>
                <Text size="xs" c="dimmed">
                  {eventEnded || eventUpcoming
                    ? phaseLabel
                    : t('admin.ad_console.next_tick', { time: roundEndsIn == null ? '—' : roundEndsIn + 's' })}
                </Text>
              </div>
              <div>
                <Text className={ops.label}>{t('admin.ad_console.enabled')}</Text>
                <Text className={ops.value}>
                  {headerEnabled} / {headerTotal}
                </Text>
                <Text size="xs" c="dimmed">
                  {showKoth
                    ? t('admin.content.ad_ops.hills_active', 'Hills')
                    : t('admin.content.ad_ops.challenges_active', 'Challenges')}
                </Text>
              </div>
              <div>
                <Text className={ops.label}>
                  {showKoth
                    ? t('admin.content.ad_ops.hill_health', 'Hill health')
                    : t('admin.content.ad_ops.service_health', 'Service health')}
                </Text>
                <Group gap="xs" wrap="wrap">
                  <HealthChip icon={mdiCheckCircle} color="teal" count={headerCounts.Ok} label="Ok" />
                  {!showKoth && counts.AdminReset > 0 && (
                    <HealthChip icon={mdiRestart} color="blue" count={counts.AdminReset} label={adminResetLabel} />
                  )}
                  {!showKoth && counts.Checking > 0 && (
                    <HealthChip icon={mdiClockOutline} color="blue" count={counts.Checking} label={checkingLabel} />
                  )}
                  <HealthChip icon={mdiAlertCircle} color="yellow" count={headerCounts.Mumble} label="Mumble" />
                  <HealthChip icon={mdiCloseCircle} color="red" count={headerCounts.Offline} label="Offline" />
                  <HealthChip
                    icon={mdiHelpCircle}
                    color="gray"
                    count={headerCounts.InternalError}
                    label={t('admin.ad_console.checker_error')}
                  />
                  <HealthChip
                    icon={mdiHelpCircle}
                    color="gray"
                    count={headerCounts.unchecked}
                    label={t('admin.content.ad_ops.health_unchecked', 'Unchecked')}
                  />
                </Group>
              </div>
            </div>
            <Group gap="sm" wrap="wrap" className={ops.toolbar}>
              <Button
                leftSection={<Icon path={mdiRefresh} size={0.9} />}
                variant="default"
                disabled={busy}
                onClick={() => {
                  mutateEngines()
                  mutate()
                  mutateKoth()
                }}
              >
                {t('admin.button.ad_ops.refresh', 'Refresh')}
              </Button>
              {!showKoth && state && <AdResetHistory gameId={numId} pending={resettingServices.size} />}
              <Button
                leftSection={<Icon path={mdiPlayCircle} size={0.9} />}
                variant="default"
                disabled={busy}
                loading={busy && pendingScoringPaused === null}
                onClick={ensureContainers}
              >
                {t('admin.button.ad_ops.ensure_containers', 'Ensure containers')}
              </Button>
              <Button
                leftSection={<Icon path={displayedScoringPaused ? mdiPlayCircle : mdiPauseCircleOutline} size={0.9} />}
                variant="default"
                color={displayedScoringPaused ? 'teal' : 'orange'}
                disabled={busy || maintenance?.state === 'Editing' || maintenance?.state === 'Applying'}
                aria-busy={pendingScoringPaused !== null}
                onClick={toggleScoringPause}
              >
                {pendingScoringPaused === true
                  ? t('admin.button.ad_ops.pausing_scoring', 'Pausing scoring…')
                  : pendingScoringPaused === false
                    ? t('admin.button.ad_ops.resuming_scoring', 'Resuming scoring…')
                    : scoringPaused
                      ? t('admin.button.ad_ops.resume_scoring', 'Resume scoring')
                      : t('admin.button.ad_ops.pause_scoring', 'Pause scoring')}
              </Button>
            </Group>
            {launchFailure?.gameId === numId && (
              <StatusAlert
                tone={launchFailure.launched ? 'warning' : 'error'}
                title={launchFailure.launched
                  ? t('admin.notification.ad_ops.ensure.partial')
                  : t('admin.notification.ad_ops.ensure.failed')}
                action={
                  <Button component={Link} to={`/admin/games/${numId}/readiness#readiness-preflight`} variant="default" size="xs">
                    {t('admin.notification.ad_ops.ensure.open')}
                  </Button>
                }
              >
                {t('admin.notification.ad_ops.ensure.detail', {
                  launched: launchFailure.launched,
                  failures: launchFailure.failures,
                })}
              </StatusAlert>
            )}
            <details className={ops.help}>
              <summary>{t('admin.ad_console.scoring_help')}</summary>
              <Text size="sm">
                {showKoth
                  ? t('admin.ad_console.koth_cadence', { tick: tickSeconds, cycle: koth?.cycleTicks ?? 3 })
                  : t('admin.content.ad_ops.tick_summary', {
                      tick: tickSeconds,
                      lifetime: adState.challenges[0]?.flagLifetimeTicks ?? 5,
                      defaultValue: 'tick {{tick}}s · lifetime {{lifetime}} ticks',
                    })}
              </Text>
              <Text size="sm">
                {t(
                  'admin.content.ad_ops.automatic_scoring_rounds',
                  'Official epoch rounds advance automatically through flag delivery and the checker pipeline. Manual advance is disabled so every scored round has complete evidence.'
                )}
              </Text>
            </details>
          </Stack>
        </Paper>

        {/* Team × challenge grid */}
        <Paper p="md" withBorder className={ops.surface}>
          <Group justify="space-between" mb="sm" wrap="wrap" gap="sm">
            <Group gap="sm" align="center">
              <Title order={2} size="h4">
                {showKoth
                  ? t('admin.content.ad_ops.koth.grid_title', 'Hills')
                  : t('admin.content.ad_ops.grid_title', 'Team status')}
              </Title>
              <Badge variant="light" color="gray">
                {showKoth
                  ? t('admin.content.ad_ops.koth.hills_count', {
                      count: kothHills.length,
                      defaultValue_one: '{{count}} hill',
                      defaultValue_other: '{{count}} hills',
                    })
                  : t('admin.content.ad_ops.teams_count', {
                      count: visibleTeams.length,
                      defaultValue: '{{count}} teams',
                    })}
              </Badge>
            </Group>
          </Group>
          {!showKoth && adState.teams.length > 0 && (
            <Stack gap="sm" mb="md">
              <div className={ops.filters}>
                <SearchInput
                  visibleLabel
                  data-ad-search
                  label={t('admin.ad_console.team_search')}
                  placeholder={t('admin.placeholder.ad_ops.search_team', 'Filter teams…')}
                  value={search}
                  onChange={setSearch}
                />
                <Select
                  label={t('admin.ad_console.challenge')}
                  value={challengeFilter}
                  data={[
                    { value: '', label: t('admin.ad_console.all_challenges') },
                    ...adState.challenges.map((c) => ({ value: String(c.challengeId), label: c.title })),
                  ]}
                  onChange={(value) => setChallengeFilter(value ?? '')}
                  searchable
                  allowDeselect={false}
                />
                <Select
                  label={t('admin.ad_console.team_health')}
                  value={healthFilter}
                  allowDeselect={false}
                  data={[
                    { value: '', label: t('admin.ad_console.any_status') },
                    { value: 'attention', label: t('admin.ad_console.attention') },
                    { value: 'AdminReset', label: adminResetLabel },
                    { value: 'Checking', label: checkingLabel },
                    { value: 'Ok', label: 'Ok' },
                    { value: 'Mumble', label: 'Mumble' },
                    { value: 'Offline', label: 'Offline' },
                    { value: 'InternalError', label: t('admin.ad_console.checker_error') },
                    { value: 'unchecked', label: t('admin.content.ad_ops.health_unchecked', 'Unchecked') },
                  ]}
                  onChange={(value) => setHealthFilter((value ?? '') as AdOpsHealthFilter)}
                />
              </div>
              <Group justify="space-between" gap="sm">
                <Text className={ops.scope} role="status">
                  {t('admin.ad_console.filtered', { count: visibleTeams.length, total: adState.teams.length })}
                </Text>
                <Group gap="sm">
                  <Switch
                    label={t('admin.ad_console.show_flags')}
                    checked={showFlags}
                    onChange={(e) => setShowFlags(e.currentTarget.checked)}
                  />
                  {(search || challengeFilter || healthFilter) && (
                    <Button
                      size="xs"
                      variant="default"
                      onClick={() => {
                        setSearch('')
                        setChallengeFilter('')
                        setHealthFilter('')
                      }}
                    >
                      {t('admin.ad_console.clear')}
                    </Button>
                  )}
                </Group>
              </Group>
              <Text className={ops.scope}>{t('admin.ad_console.scope')}</Text>
            </Stack>
          )}

          {showKoth && koth ? (
            <KothOpsPanel
              gameId={numId}
              koth={koth}
              onShell={openShell}
              onToggleHill={toggleHill}
              pendingHillStates={pendingHillStates}
              onMutate={() => mutateKoth()}
            />
          ) : adState.teams.length === 0 ? (
            <EventTeamsEmpty gameId={numId} task="operations" />
          ) : (
            <ScrollArea.Autosize
              mah="70vh"
              type="auto"
              viewportProps={{
                tabIndex: 0,
                'aria-label': t('admin.content.ad_ops.table_caption', 'Attack-defense team service status'),
              }}
            >
              <Table verticalSpacing="xs" striped highlightOnHover withColumnBorders className={ops.matrix}>
                <Table.Caption>
                  {t('admin.content.ad_ops.table_caption', 'Attack-defense team service status')}
                </Table.Caption>
                <Table.Thead className={tableClasses.thead}>
                  <Table.Tr>
                    <Table.Th scope="col" className={tableClasses.corner}>
                      {t('admin.content.ad_ops.column_team', 'Team')}
                    </Table.Th>
                    {visibleChallenges.map((c) => (
                      <Table.Th scope="col" key={c.challengeId}>
                        <Group gap={6} wrap="nowrap" justify="space-between">
                          <Text
                            className={ops.teamName}
                            title={c.title}
                            fw="bold"
                            size="sm"
                            c={c.isEnabled ? undefined : 'dimmed'}
                            style={{ flex: 1, minWidth: 0 }}
                          >
                            {c.title}
                          </Text>
                          {c.isEnabled ? (
                            <Tooltip
                              label={t('admin.content.ad_ops.teams_with_container', {
                                count: c.teamsWithLiveContainer ?? 0,
                                defaultValue: '{{count}} live',
                              })}
                              withArrow
                            >
                              <Badge size="xs" variant="light" color={c.teamsWithLiveContainer ? 'blue' : 'gray'}>
                                {c.teamsWithLiveContainer ?? 0}
                              </Badge>
                            </Tooltip>
                          ) : (
                            <Tooltip
                              label={t(
                                'admin.tooltip.ad_ops.challenge_off',
                                'Disabled on the Challenges page — no scoring or flag rotation'
                              )}
                              withArrow
                            >
                              <Badge size="xs" variant="light" color="gray">
                                {t('admin.content.ad_ops.challenge_off', 'off')}
                              </Badge>
                            </Tooltip>
                          )}
                        </Group>
                      </Table.Th>
                    ))}
                  </Table.Tr>
                </Table.Thead>
                <Table.Tbody>
                  {visibleTeams.map((row) => (
                    <Table.Tr key={row.participationId} data-ad-team={row.participationId}>
                      <Table.Td className={tableClasses.left}>
                        <Text fw="bold" size="sm" className={ops.teamName}>
                          {row.teamName}
                        </Text>
                      </Table.Td>
                      {visibleChallenges.map((c) => {
                        const cell = row.services.find((s) => s.challengeId === c.challengeId)
                        const address = serviceAddress(cell)
                        const sm = statusMeta(cell?.lastCheckStatus)
                        const checking = cell?.lastCheckStatus === 'Checking'
                        const exempt = cell?.lastCheckStatus === 'AdminReset'
                        // Announce the same status the badge shows.
                        const statusLabel = checking
                          ? checkingLabel
                          : exempt
                            ? adminResetLabel
                            : cell?.lastCheckStatus === 'InternalError'
                              ? t('admin.ad_console.checker_error')
                              : (cell?.lastCheckStatus ?? t('admin.content.ad_ops.health_unchecked', 'Unchecked'))
                        return (
                          <Table.Td key={c.challengeId} data-ad-cell={cell?.adTeamServiceId}>
                            {cell ? (
                              <Stack gap={6}>
                                <Group justify="space-between" wrap="wrap" gap={4}>
                                  <Menu
                                    shadow="md"
                                    position="bottom-start"
                                    withinPortal
                                    disabled={checking || cell.lastCheckId == null}
                                  >
                                    <Menu.Target>
                                      <UnstyledButton
                                        disabled={checking || cell.lastCheckId == null}
                                        className={tableClasses.statusControl}
                                        aria-label={checking ? checkingLabel : t('admin.tooltip.ad_ops.override_status', {
                                          defaultValue: 'Override SLA verdict. Current status: {{status}}',
                                          status: statusLabel,
                                        })}
                                      >
                                        <Badge
                                          className={ops.healthBadge}
                                          size="sm"
                                          color={sm.color}
                                          variant={cell.lastCheckStatus ? 'light' : 'outline'}
                                          leftSection={<Icon path={sm.icon} size={0.55} />}
                                        >
                                          {statusLabel}
                                        </Badge>
                                      </UnstyledButton>
                                    </Menu.Target>
                                    <Menu.Dropdown>
                                      <Menu.Label>
                                        {t('admin.content.ad_ops.override_label', 'Override SLA verdict')}
                                      </Menu.Label>
                                      {OVERRIDE_STATUSES.map((s) => (
                                        <Menu.Item
                                          key={s.value}
                                          leftSection={
                                            <Icon
                                              path={s.icon}
                                              size={0.7}
                                              color={`var(--mantine-color-${s.color}-6)`}
                                            />
                                          }
                                          onClick={() =>
                                            cell.lastCheckId != null && overrideCheck(cell.lastCheckId, s.value)
                                          }
                                        >
                                          {s.value}
                                        </Menu.Item>
                                      ))}
                                    </Menu.Dropdown>
                                  </Menu>
                                  <Group gap={2} wrap="wrap">
                                    <Tooltip label={t('admin.service_history.title')} withArrow>
                                      <ActionIcon
                                        size="xl"
                                        variant="subtle"
                                        aria-label={t('admin.service_history.open', { team: row.teamName, challenge: c.title })}
                                        onClick={(event) => {
                                          historyTrigger.current = event.currentTarget
                                          setHistory({
                                            gameId: numId, service: cell.adTeamServiceId, label: `${row.teamName} · ${c.title}`,
                                            participationId: row.participationId, challengeId: c.challengeId,
                                          })
                                        }}
                                      >
                                        <Icon path={mdiHistory} size={0.8} aria-hidden="true" />
                                      </ActionIcon>
                                    </Tooltip>
                                    {cell.containerGuid && !cell.selfHosted && (
                                      <Tooltip
                                        label={t('admin.tooltip.ad_ops.shell', 'Open a shell in this container')}
                                        withArrow
                                      >
                                        <ActionIcon
                                          size="xl"
                                          aria-label={t('admin.tooltip.ad_ops.shell', 'Open a shell in this container')}
                                          onClick={() =>
                                            setExecTarget({
                                              guid: cell.containerGuid!,
                                              title: `${row.teamName} · ${c.title}`,
                                            })
                                          }
                                        >
                                          <Icon path={mdiConsole} size={0.7} />
                                        </ActionIcon>
                                      </Tooltip>
                                    )}
                                    {!cell.selfHosted && (
                                      <Tooltip
                                        label={t(
                                          'admin.tooltip.ad_ops.restart',
                                          'Reset to base image — wipes the team’s changes (bypasses player cooldown)'
                                        )}
                                        withArrow
                                      >
                                        <ActionIcon
                                          size="xl"
                                          color="red"
                                          loading={resettingServices.has(cell.adTeamServiceId)}
                                          disabled={resettingServices.has(cell.adTeamServiceId)}
                                          aria-label={t(
                                            'admin.tooltip.ad_ops.reset',
                                            'Reset container to its base image'
                                          )}
                                          onClick={() => resetCell(cell)}
                                        >
                                          <Icon path={mdiRestart} size={0.7} />
                                        </ActionIcon>
                                      </Tooltip>
                                    )}
                                    {!cell.selfHosted && (cell.snapshotAvailable || cell.containerGuid) && (
                                      <Tooltip
                                        label={
                                          cell.snapshotAvailable
                                            ? t('admin.tooltip.ad_ops.snapshot', 'Inspect post-game snapshot')
                                            : t(
                                                'admin.tooltip.ad_ops.snapshot_live',
                                                'Inspect filesystem changes (live)'
                                              )
                                        }
                                        withArrow
                                      >
                                        <Indicator
                                          disabled={cell.changedFileCount == null}
                                          label={cell.changedFileCount}
                                          size={15}
                                          color="grape"
                                          offset={3}
                                        >
                                          <ActionIcon
                                            size="xl"
                                            aria-label={t('admin.tooltip.ad_ops.snapshot', 'Open file snapshot')}
                                            onClick={() => openSnapshot(cell)}
                                          >
                                            <Icon path={mdiFileTree} size={0.7} />
                                          </ActionIcon>
                                        </Indicator>
                                      </Tooltip>
                                    )}
                                  </Group>
                                </Group>
                                {cell.selfHosted && (
                                  <Tooltip
                                    label={t(
                                      'admin.tooltip.ad_ops.self_hosted',
                                      'The team runs this service and controls its deployments.'
                                    )}
                                  >
                                    <Badge size="xs" color="grape" variant="light" style={{ width: 'fit-content' }}>
                                      {t('admin.content.ad_ops.self_hosted', 'self-hosted')}
                                    </Badge>
                                  </Tooltip>
                                )}
                                {isPlatformAdmin(user?.role) && (
                                  <ByocSourceHistory
                                    hostedSsh={!cell.selfHosted}
                                    gameId={numId}
                                    serviceId={cell.adTeamServiceId}
                                  />
                                )}
                                {address && (
                                  <CopyButton value={address}>
                                    {({ copied, copy }) => (
                                      <Tooltip
                                        label={
                                          copied
                                            ? t('game.tooltip.copy.copied', 'Copied')
                                            : t('game.tooltip.copy.ip_port', 'Copy IP:port')
                                        }
                                      >
                                        <UnstyledButton
                                          onClick={copy}
                                          aria-label={`${t('game.tooltip.copy.ip_port', 'Copy IP:port')}: ${address}`}
                                          className={tableClasses.copyControl}
                                        >
                                          <Text className={misc.ffmono} size="xs">
                                            {address}
                                          </Text>
                                        </UnstyledButton>
                                      </Tooltip>
                                    )}
                                  </CopyButton>
                                )}
                                {showFlags && cell.currentFlag && (
                                  <CopyButton value={cell.currentFlag}>
                                    {({ copied, copy }) => (
                                      <Tooltip
                                        label={
                                          copied
                                            ? t('game.tooltip.copy.copied', 'Copied')
                                            : t('admin.tooltip.ad_ops.copy_flag', 'Copy current flag')
                                        }
                                      >
                                        <UnstyledButton
                                          onClick={copy}
                                          aria-label={t('admin.tooltip.ad_ops.copy_flag', 'Copy current flag')}
                                          className={tableClasses.copyControl}
                                        >
                                          <Text className={misc.ffmono} size="xs" c="dimmed" truncate maw="14rem">
                                            {cell.currentFlag}
                                          </Text>
                                        </UnstyledButton>
                                      </Tooltip>
                                    )}
                                  </CopyButton>
                                )}
                              </Stack>
                            ) : (
                              <Text size="xs" c="dimmed">
                                {t('admin.ad_console.no_service')}
                              </Text>
                            )}
                          </Table.Td>
                        )
                      })}
                    </Table.Tr>
                  ))}
                  {visibleTeams.length === 0 && (
                    <Table.Tr>
                      <Table.Td colSpan={visibleChallenges.length + 1}>
                        <Text ta="center" c="dimmed" py="md" size="sm">
                          {t('admin.content.ad_ops.no_team_match', 'No teams match the filter.')}
                        </Text>
                      </Table.Td>
                    </Table.Tr>
                  )}
                </Table.Tbody>
              </Table>
            </ScrollArea.Autosize>
          )}
        </Paper>
      </Stack>
    </WithGameEditTab>
  )
}

export default AdOps
