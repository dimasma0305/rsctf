import {
  Accordion,
  Avatar,
  Badge,
  Button,
  Group,
  Input,
  Paper,
  ScrollArea,
  Stack,
  Switch,
  Table,
  Text,
  VisuallyHidden,
} from '@mantine/core'
import { useLocalStorage } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import { mdiArrowRight, mdiCheck, mdiClose, mdiKeyAlert, mdiRefresh, mdiTarget } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Empty } from '@Components/Empty'
import { RequireRole } from '@Components/WithRole'
import { ParticipationStatusControl } from '@Components/admin/ParticipationStatusControl'
import { SwitchLabel } from '@Components/admin/SwitchLabel'
import { LoadingState } from '@Components/ui/LoadingState'
import { RetryButton } from '@Components/ui/RetryButton'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { tableScrollProps } from '@Components/ui/TableViewport'
import { useLanguage } from '@Utils/I18n'
import { showErrorMsg, tryGetErrorMsg, useParticipationStatusMap } from '@Utils/Shared'
import { useDisplayInputStyles } from '@Utils/ThemeOverride'
import { useCheatIncidentFeed } from '@Hooks/useCheatIncidentFeed'
import { useUserRole } from '@Hooks/useUser'
import api, { CheatInfoModel, ParticipationEditModel, ParticipationStatus, Role } from '@Api'
import accordion from '@Styles/Accordion.module.css'
import classes from './CheatSubmissionLog.module.css'
import type { IncidentTeam } from './reviewQueue'

enum CheatType {
  Submit = 'Submit',
  Owned = 'Owned',
}

const CheatTypeMap = new Map([
  [
    CheatType.Submit,
    {
      color: 'orange',
      iconPath: mdiTarget,
    },
  ],
  [
    CheatType.Owned,
    {
      color: 'red',
      iconPath: mdiKeyAlert,
    },
  ],
])

interface CheatSubmissionInfo {
  key: string
  time?: dayjs.Dayjs
  answer?: string
  user?: string
  challenge?: string
  relatedTeam?: string
  cheatType: CheatType
}

interface CheatTeamInfo {
  name?: string
  avatar?: string | null
  teamId?: number
  status?: ParticipationStatus
  lastSubmitTime?: dayjs.Dayjs
  participateId?: number
  division?: string | null
  divisionId?: number | null
  submissionInfo: Set<CheatSubmissionInfo>
}

interface KeyedCheatInfo {
  info: CheatInfoModel
  key: string
}

/**
 * The API does not expose a submission ID, so build a deterministic identity from
 * every wire field that identifies an incident. The occurrence suffix keeps exact
 * duplicate records collision-free without tying unrelated rows to their sort index.
 */
const ToKeyedCheatInfo = (cheatInfo: CheatInfoModel[]): KeyedCheatInfo[] => {
  const occurrences = new Map<string, number>()

  return cheatInfo.map((info) => {
    const signature = JSON.stringify([
      info.submission?.time ?? null,
      info.submission?.answer ?? null,
      info.submission?.status ?? null,
      info.submission?.user ?? null,
      info.submission?.team ?? null,
      info.submission?.challenge ?? null,
      info.ownedTeam?.id ?? null,
      info.submitTeam?.id ?? null,
    ])
    const occurrence = occurrences.get(signature) ?? 0
    occurrences.set(signature, occurrence + 1)

    return { info, key: JSON.stringify([signature, occurrence]) }
  })
}

const ToCheatTeamInfo = (cheatInfo: CheatInfoModel[]) => {
  const cheatTeamInfo = new Map<number, CheatTeamInfo>()
  for (const { info, key } of ToKeyedCheatInfo(cheatInfo)) {
    const { ownedTeam, submitTeam, submission } = info
    if (!ownedTeam || !submitTeam || !submission) continue

    const time = submission.time === undefined ? undefined : dayjs(submission.time)

    for (const part of [ownedTeam, submitTeam]) {
      if (!cheatTeamInfo.has(part.id ?? -1)) {
        cheatTeamInfo.set(part.id ?? -1, {
          name: part.team?.name,
          avatar: part.team?.avatar,
          teamId: part.team?.id,
          status: part.status,
          participateId: part.id,
          divisionId: part.divisionId,
          division: part.division,
          lastSubmitTime: time,
          submissionInfo: new Set<CheatSubmissionInfo>(),
        })
      }
    }

    const ownedTeamInfo = cheatTeamInfo.get(ownedTeam.id ?? -1)
    const submitTeamInfo = cheatTeamInfo.get(submitTeam.id ?? -1)

    if (!ownedTeamInfo || !submitTeamInfo) continue

    if (ownedTeamInfo.lastSubmitTime?.isBefore(time)) {
      ownedTeamInfo.lastSubmitTime = time
    }

    const cheatSubmissionInfo: CheatSubmissionInfo = {
      key: JSON.stringify([key, CheatType.Owned]),
      time: time,
      answer: submission.answer,
      user: submission.user,
      challenge: submission.challenge,
      cheatType: CheatType.Owned,
      relatedTeam: submitTeam.team?.name,
    }

    ownedTeamInfo.submissionInfo.add(cheatSubmissionInfo)

    if (submitTeamInfo.lastSubmitTime?.isBefore(time)) {
      submitTeamInfo.lastSubmitTime = time
    }

    const cheatSubmissionSourceInfo: CheatSubmissionInfo = {
      ...cheatSubmissionInfo,
      key: JSON.stringify([key, CheatType.Submit]),
      cheatType: CheatType.Submit,
      relatedTeam: ownedTeam.team?.name,
    }

    submitTeamInfo.submissionInfo.add(cheatSubmissionSourceInfo)
  }
  return cheatTeamInfo
}

const SubmittedAnswer: FC<Pick<CheatSubmissionInfo, 'answer' | 'challenge'>> = ({ answer, challenge }) => {
  const { t } = useTranslation()
  const { classes: inputClasses } = useDisplayInputStyles({ ff: 'monospace' })
  return (
    <Input
      variant="unstyled"
      value={answer}
      readOnly
      size="sm"
      classNames={inputClasses}
      aria-label={t('game.label.cheat_info.answer_for_challenge', 'Submitted answer for {{challenge}}', {
        challenge: challenge ?? t('common.label.challenge', 'challenge'),
      })}
    />
  )
}

interface CheatSubmissionInfoProps {
  submissionInfo: CheatSubmissionInfo
}

const CheatSubmissionInfo: FC<CheatSubmissionInfoProps> = (props) => {
  const { submissionInfo } = props
  const type = CheatTypeMap.get(submissionInfo.cheatType)!
  const owned = submissionInfo.cheatType === CheatType.Owned
  const { locale } = useLanguage()
  const { t } = useTranslation()

  return (
    <div className={classes.incident}>
      <div className={classes.when}>
        <Badge color={type.color} variant="light" leftSection={<Icon path={type.iconPath} size={0.65} aria-hidden />}>
          {owned
            ? t('game.label.cheat_info.owned_flag', 'Flag owner')
            : t('game.label.cheat_info.submitted_flag', 'Submitted flag')}
        </Badge>
        <span className={classes.time}>
          {submissionInfo.time ? submissionInfo.time.locale(locale).format('SL HH:mm:ss') : '—'}
        </span>
      </div>
      <div>
        <Text size="xs" c="dimmed">
          {owned ? t('game.label.cheat_info.submit_team') : t('game.label.cheat_info.owned_team')}
        </Text>
        <Text size="sm" fw={600}>
          {submissionInfo.relatedTeam ?? '—'}
        </Text>
      </div>
      <div>
        <Text size="xs" c="dimmed">
          {t('game.label.cheat_info.submit_user')}
        </Text>
        <Text size="sm">{submissionInfo.user ?? '—'}</Text>
      </div>
      <div className={classes.answer}>
        <Text fw={600} size="sm">
          {submissionInfo.challenge}
        </Text>
        <SubmittedAnswer answer={submissionInfo.answer} challenge={submissionInfo.challenge} />
      </div>
    </div>
  )
}

interface CheatInfoItemProps {
  userRole: Role
  disabled: boolean
  cheatTeamInfo: CheatTeamInfo
  setParticipation: (id: number, model: ParticipationEditModel) => Promise<void>
}

const CheatInfoItem: FC<CheatInfoItemProps> = (props) => {
  const { cheatTeamInfo, disabled, userRole, setParticipation } = props
  const part = useParticipationStatusMap().get(cheatTeamInfo.status!)
  const submitted = [...cheatTeamInfo.submissionInfo].filter((row) => row.cheatType === CheatType.Submit).length
  const owned = cheatTeamInfo.submissionInfo.size - submitted

  const { t } = useTranslation()
  const { locale } = useLanguage()

  return (
    <Accordion.Item value={cheatTeamInfo.participateId!.toString()}>
      <div className={classes.teamHeader}>
        <Accordion.Control className={classes.teamControl}>
          <div className={classes.identity}>
            <Avatar imageProps={{ loading: 'lazy' }} aria-hidden="true" src={cheatTeamInfo.avatar}>
              {!cheatTeamInfo.name ? 'T' : cheatTeamInfo.name.slice(0, 1)}
            </Avatar>
            <div className={classes.teamName}>
              <Group gap={4}>
                <Text component="span" fw={700} size="sm">
                  {!cheatTeamInfo.name ? t('admin.placeholder.games.participation.team') : cheatTeamInfo.name}
                </Text>
                {cheatTeamInfo?.division && (
                  <Badge size="sm" variant="outline">
                    {cheatTeamInfo.division}
                  </Badge>
                )}
              </Group>
              <Group gap="xs" mt={4}>
                {submitted > 0 && (
                  <Text component="span" size="xs" fw={600} c="var(--app-warning-text)">
                    {t('game.label.cheat_info.submitted_flag', 'Submitted flag')} · {submitted}
                  </Text>
                )}
                {owned > 0 && (
                  <Text component="span" size="xs" fw={600}>
                    {t('game.label.cheat_info.owned_flag', 'Flag owner')} · {owned}
                  </Text>
                )}
                <span className={classes.time}>
                  {cheatTeamInfo.lastSubmitTime ? cheatTeamInfo.lastSubmitTime.locale(locale).format('SL LTS') : '—'}
                </span>
              </Group>
            </div>
            <Badge color={part?.color ?? 'gray'} variant="light">
              {part?.title ?? t('common.label.unknown', 'Unknown')}
            </Badge>
          </div>
        </Accordion.Control>
        {part && RequireRole(Role.Admin, userRole) && (
          <ParticipationStatusControl
            disabled={disabled}
            participation={{
              id: cheatTeamInfo.participateId!,
              divisionId: cheatTeamInfo.divisionId!,
              status: cheatTeamInfo.status!,
            }}
            setParticipation={setParticipation}
            className={classes.teamActions}
            gap="xs"
            wrap="wrap"
            role="group"
            aria-label={cheatTeamInfo.name ?? t('admin.placeholder.games.participation.team')}
          />
        )}
      </div>
      <Accordion.Panel>
        <Stack gap={0}>
          {[...cheatTeamInfo.submissionInfo]
            .sort((a, b) => (b.time?.valueOf() ?? 0) - (a.time?.valueOf() ?? 0))
            .map((submissionInfo) => (
              <CheatSubmissionInfo key={submissionInfo.key} submissionInfo={submissionInfo} />
            ))}
        </Stack>
      </Accordion.Panel>
    </Accordion.Item>
  )
}

const CheatSubmissionEmptyState: FC = () => {
  const { t } = useTranslation()

  return (
    <Empty
      title={t('game.content.cheat.submissions_empty_title', 'No suspicious flag submissions yet')}
      description={t(
        'game.content.cheat.submissions_empty_description',
        'New flag-sharing incidents will appear here automatically.'
      )}
    />
  )
}

interface CheatInfoTeamViewProps {
  disabled: boolean
  cheatInfo: CheatInfoModel[]
  setParticipation: (id: number, model: ParticipationEditModel) => Promise<void>
}

const CheatInfoTeamView: FC<CheatInfoTeamViewProps> = (props) => {
  const { role } = useUserRole()
  const { cheatInfo, disabled, setParticipation } = props
  const cheatTeamInfo = useMemo(() => ToCheatTeamInfo(cheatInfo), [cheatInfo])

  const { t } = useTranslation()

  return (
    <ScrollArea.Autosize
      {...tableScrollProps}
      mah="clamp(15rem, 62dvh, 44rem)"
      viewportProps={{
        role: 'region',
        tabIndex: 0,
        'aria-label': t('game.label.cheat_info.team_view_region', 'Suspicious submissions grouped by team'),
      }}
    >
      <Stack gap="xs" w="100%">
        {cheatTeamInfo.size === 0 ? (
          <CheatSubmissionEmptyState />
        ) : (
          <Accordion
            multiple
            variant="contained"
            chevronPosition="left"
            classNames={accordion}
            className={accordion.root}
          >
            {[...cheatTeamInfo.values()]
              .sort((a, b) => (b.lastSubmitTime?.unix() ?? 0) - (a.lastSubmitTime?.unix() ?? 0))
              .map((team) => (
                <CheatInfoItem
                  key={team.participateId}
                  userRole={role ?? Role.User}
                  cheatTeamInfo={team}
                  disabled={disabled}
                  setParticipation={setParticipation}
                />
              ))}
          </Accordion>
        )}
      </Stack>
    </ScrollArea.Autosize>
  )
}

interface CheatInfoTableViewProps {
  cheatInfo: CheatInfoModel[]
}

const CheatInfoTableView: FC<CheatInfoTableViewProps> = (props) => {
  const { t } = useTranslation()
  const { locale } = useLanguage()

  const rows = ToKeyedCheatInfo(props.cheatInfo)
    .sort((a, b) => (b.info.submission?.time ?? 0) - (a.info.submission?.time ?? 0))
    .map(({ info: item, key }) => (
      <Table.Tr key={key}>
        <Table.Td className={classes.time}>
          {dayjs(item.submission?.time).locale(locale).format('SL HH:mm:ss')}
        </Table.Td>
        <Table.Td fw={600}>{item.ownedTeam?.team?.name ?? t('common.label.team', 'Team')}</Table.Td>
        <Table.Td>
          <span
            className={classes.direction}
            role="img"
            aria-label={t(
              'game.label.cheat_info.submission_direction',
              'Flag submitted from owner team to submitting team'
            )}
          >
            <Icon path={mdiArrowRight} size={0.8} aria-hidden />
          </span>
        </Table.Td>
        <Table.Td fw={600}>{item.submitTeam?.team?.name ?? t('common.label.team', 'Team')}</Table.Td>
        <Table.Td>{item.submission?.user ?? t('common.label.user', 'User')}</Table.Td>
        <Table.Td>{item.submission?.challenge ?? t('common.label.challenge', 'Challenge')}</Table.Td>
        <Table.Td className={classes.answer}>
          <SubmittedAnswer answer={item.submission?.answer} challenge={item.submission?.challenge} />
        </Table.Td>
      </Table.Tr>
    ))

  return (
    <Paper withBorder>
      <ScrollArea.Autosize
        {...tableScrollProps}
        mah="clamp(15rem, 62dvh, 44rem)"
        viewportProps={{
          role: 'region',
          tabIndex: 0,
          'aria-label': t('game.label.cheat_info.submission_log_caption', 'Suspicious flag submission log'),
        }}
      >
        <Table className={classes.table} stickyHeader highlightOnHover>
          <Table.Caption>
            <VisuallyHidden>
              {t('game.label.cheat_info.submission_log_caption', 'Suspicious flag submission log')}
            </VisuallyHidden>
          </Table.Caption>
          <Table.Thead hidden={!rows.length}>
            <Table.Tr>
              <Table.Th scope="col" w="10rem">
                {t('common.label.time')}
              </Table.Th>
              <Table.Th scope="col" miw="8rem">
                {t('game.label.cheat_info.owned_team')}
              </Table.Th>
              <Table.Th scope="col">
                <VisuallyHidden>{t('game.label.cheat_info.direction', 'Submission direction')}</VisuallyHidden>
              </Table.Th>
              <Table.Th scope="col" miw="8rem">
                {t('game.label.cheat_info.submit_team')}
              </Table.Th>
              <Table.Th scope="col" miw="7rem">
                {t('game.label.cheat_info.submit_user')}
              </Table.Th>
              <Table.Th scope="col" miw="8rem">
                {t('common.label.challenge')}
              </Table.Th>
              <Table.Th scope="col" miw="15rem">
                {t('common.label.flag')}
              </Table.Th>
            </Table.Tr>
          </Table.Thead>
          <Table.Tbody>
            {rows.length === 0 ? (
              <Table.Tr>
                <Table.Td colSpan={7}>
                  <CheatSubmissionEmptyState />
                </Table.Td>
              </Table.Tr>
            ) : (
              rows
            )}
          </Table.Tbody>
        </Table>
      </ScrollArea.Autosize>
    </Paper>
  )
}

interface CheatSubmissionLogProps {
  gameId: number
  active?: boolean
  teamFilter: IncidentTeam | null
  clearTeam: () => void
}

export const CheatSubmissionLog: FC<CheatSubmissionLogProps> = ({ gameId, active = true, teamFilter, clearTeam }) => {
  const {
    data: cheatInfo,
    error,
    isLoading,
    isValidating,
    mutate,
    loadingOlder,
    hasOlder,
    loadOlder,
    updateRows,
  } = useCheatIncidentFeed(gameId, active)

  const [disabled, setDisabled] = useState(false)
  const searchRef = useRef<HTMLInputElement>(null)
  const [search, setSearch] = useState('')
  const [teamView, setTeamView] = useLocalStorage({
    key: 'cheat-info-team-view',
    defaultValue: true,
    getInitialValueInEffect: false,
  })

  const { t } = useTranslation()
  const query = search.trim().toLowerCase()
  // Filter loaded rows before grouping so both sides of each match stay visible.
  const matches = useMemo(() => {
    if (!query && !teamFilter) return cheatInfo
    return cheatInfo.filter(({ ownedTeam, submitTeam, submission }) => {
      if (teamFilter && ownedTeam?.id !== teamFilter.participationId && submitTeam?.id !== teamFilter.participationId)
        return false
      return (
        !query ||
        [ownedTeam?.team?.name, submitTeam?.team?.name, submission?.user, submission?.challenge].some((field) =>
          field?.toLowerCase().includes(query)
        )
      )
    })
  }, [cheatInfo, query, teamFilter])

  const clearTeamFilter = () => {
    clearTeam()
    searchRef.current?.focus()
  }

  const refresh = async () => {
    try {
      await mutate()
    } catch {
      // SWR exposes the request error on the next render.
    }
  }

  const setParticipation = async (id: number, model: ParticipationEditModel) => {
    setDisabled(true)
    try {
      await api.admin.adminParticipation(id, model)
      updateRows((current) =>
        current.map((info) => ({
          ...info,
          ownedTeam:
            info.ownedTeam?.id === id
              ? { ...info.ownedTeam, status: model.status ?? info.ownedTeam.status }
              : info.ownedTeam,
          submitTeam:
            info.submitTeam?.id === id
              ? { ...info.submitTeam, status: model.status ?? info.submitTeam.status }
              : info.submitTeam,
        }))
      )
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.participation.updated'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (err: any) {
      showErrorMsg(err, t)
    } finally {
      setDisabled(false)
    }
  }

  const failure = error ? (
    <StatusAlert
      tone="error"
      title={
        cheatInfo.length === 0
          ? t('game.content.cheat.submissions_load_failed_title', 'Failed to load suspicious submissions')
          : t('game.content.cheat.submissions_refresh_failed_title', 'Could not refresh suspicious submissions')
      }
      action={
        <RetryButton loading={isValidating} onRetry={refresh}>
          {t('common.button.retry', 'Retry')}
        </RetryButton>
      }
    >
      <Text size="sm">{tryGetErrorMsg(error, t)}</Text>
    </StatusAlert>
  ) : null

  if (error && cheatInfo.length === 0) return failure

  if (isLoading) {
    return (
      <LoadingState
        height="30vh"
        showLabel
        label={t('game.label.cheat_info.loading', 'Loading suspicious submissions…')}
      />
    )
  }

  return (
    <Stack gap="sm" className={classes.root}>
      {failure}
      <div className={classes.toolbar}>
        <SearchInput
          visibleLabel
          inputRef={searchRef}
          label={t('game.label.submissions.search', 'Search submissions')}
          placeholder={[t('common.label.team'), t('common.label.user'), t('common.label.challenge')].join(', ')}
          value={search}
          onChange={setSearch}
        />
        <Switch
          label={SwitchLabel(
            t('game.content.team_view.label', 'Team View'),
            t('game.content.team_view.description', 'Group by team')
          )}
          checked={teamView}
          onChange={(e) => setTeamView(e.currentTarget.checked)}
        />
        <Button
          variant="default"
          leftSection={<Icon path={mdiRefresh} size={0.8} aria-hidden />}
          loading={isValidating}
          aria-busy={isValidating}
          aria-label={t('game.label.cheat_info.refresh', 'Refresh suspicious submissions')}
          onClick={() => void refresh()}
        >
          {t('game.button.cheat_info.refresh', 'Refresh')}
        </Button>
      </div>
      {teamFilter && (
        <Button
          size="xs"
          variant="default"
          w="fit-content"
          rightSection={<Icon path={mdiClose} size={0.75} aria-hidden />}
          aria-label={t('game.cheat_analysis.remove_filter', 'Remove {{field}} filter', { field: teamFilter.name })}
          onClick={clearTeamFilter}
        >
          {teamFilter.name}
        </Button>
      )}
      <Text role="status" aria-live="polite" aria-atomic="true" size="xs" c="dimmed" className={classes.count}>
        {t('admin.operations.matches', '{{count}} matching / {{total}} loaded', {
          count: matches.length,
          total: cheatInfo.length,
        })}
      </Text>
      {(query || teamFilter) && !matches.length ? (
        <Empty
          title={t('common.workspace.no_matches', 'No matches found')}
          action={
            <Button
              variant="default"
              onClick={() => {
                if (query) setSearch('')
                else clearTeam()
                searchRef.current?.focus()
              }}
            >
              {query
                ? t('common.workspace.clear_search', 'Clear search')
                : t('game.cheat_analysis.all_teams', 'All teams')}
            </Button>
          }
        />
      ) : teamView ? (
        <CheatInfoTeamView disabled={disabled} cheatInfo={matches} setParticipation={setParticipation} />
      ) : (
        <CheatInfoTableView cheatInfo={matches} />
      )}
      {hasOlder && (
        <Button
          variant="default"
          loading={loadingOlder}
          aria-busy={loadingOlder}
          disabled={loadingOlder}
          onClick={() => void loadOlder()}
          aria-label={t('game.label.cheat_info.load_older', 'Load older suspicious submissions')}
          mx="auto"
        >
          {t('game.button.cheat_info.load_older', 'Load older incidents')}
        </Button>
      )}
    </Stack>
  )
}
