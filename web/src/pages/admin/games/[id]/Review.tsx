import {
  Accordion,
  ActionIcon,
  Avatar,
  Badge,
  Box,
  Button,
  Center,
  Group,
  ScrollArea,
  Select,
  Stack,
  Text,
  VisuallyHidden,
} from '@mantine/core'
import { useDebouncedValue, useInputState } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import {
  mdiCheck,
  mdiClose,
  mdiEmailOutline,
  mdiPencil,
  mdiPhoneOutline,
  mdiStar,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { ScrollingText } from '@Components/ScrollingText'
import { ParticipationDivisionEditModal } from '@Components/admin/ParticipationDivisionEditModal'
import { ParticipationStatusControl } from '@Components/admin/ParticipationStatusControl'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { LoadingState } from '@Components/ui/LoadingState'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { SearchInput } from '@Components/ui/SearchInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { tableScrollProps } from '@Components/ui/TableViewport'
import { showErrorMsg, useParticipationStatusMap } from '@Utils/Shared'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api, {
  ParticipationEditModel,
  ParticipationReviewMemberModel,
  ParticipationReviewSummaryModel,
  ParticipationStatus,
} from '@Api'
import classes from '@Styles/Accordion.module.css'
import reviewClasses from '@Styles/Review.module.css'

interface MemberItemProps {
  user: ParticipationReviewMemberModel
}

const MemberItem: FC<MemberItemProps> = ({ user }) => {
  const { t } = useTranslation()
  const displayName = user.userName || t('admin.placeholder.empty')

  return (
    <Box className={reviewClasses.memberRow}>
      <Avatar alt={t('account.content.avatar_alt', '{{user}} avatar', { user: displayName })} src={user.avatar}>
        {displayName.slice(0, 1)}
      </Avatar>
      <Stack gap={4} miw={0}>
        <Group gap="xs">
          <Text size="sm" fw={600} className={reviewClasses.memberValue}>
            {displayName}
          </Text>
          {user.realName && (
            <Text size="sm" c="dimmed" className={reviewClasses.memberValue}>
              <VisuallyHidden>{t('account.label.real_name')} </VisuallyHidden>
              {user.realName}
            </Text>
          )}
        </Group>
        {(user.email || user.phone || user.stdNumber) && (
          <Group gap="md" style={{ rowGap: 4 }}>
            {[
              { label: t('account.label.email'), value: user.email, icon: mdiEmailOutline },
              { label: t('account.label.phone'), value: user.phone, icon: mdiPhoneOutline },
              { label: t('account.label.student_id'), value: user.stdNumber },
            ].map(({ label, value, icon }) =>
              value ? (
                <Text key={label} size="sm" className={reviewClasses.contact}>
                  {icon ? (
                    <>
                      <Icon path={icon} size={0.75} aria-hidden />
                      <VisuallyHidden>{label} </VisuallyHidden>
                    </>
                  ) : (
                    <Text span size="sm" c="dimmed">
                      {label}
                    </Text>
                  )}
                  <span className={reviewClasses.memberValue}>{value}</span>
                </Text>
              ) : null
            )}
          </Group>
        )}
      </Stack>
      <Group gap="sm" className={reviewClasses.memberStatus}>
        {user.isCaptain && (
          <Group gap={4} wrap="nowrap">
            <Icon path={mdiStar} color="var(--app-warning-text)" size={0.8} aria-hidden />
            <Text size="sm" fw={500}>
              {t('team.content.role.captain')}
            </Text>
          </Group>
        )}
        <Text size="sm" fw="bold" c={user.isRegistered ? 'var(--app-positive-text)' : 'var(--app-warning-text)'}>
          {user.isRegistered
            ? t('admin.content.games.review.participation.joined')
            : t('admin.content.games.review.participation.not_joined')}
        </Text>
      </Group>
    </Box>
  )
}

interface ParticipationItemProps {
  gameId: number
  participation: ParticipationReviewSummaryModel
  expanded: boolean
  disabled: boolean
  onEditDiv: () => void
  setParticipation: (id: number, model: ParticipationEditModel) => Promise<void>
  hasDivisions: boolean
  divisionName?: string | null
}

const ParticipationItem: FC<ParticipationItemProps> = (props) => {
  const { gameId, participation, expanded, disabled, onEditDiv, setParticipation, hasDivisions, divisionName } = props
  const part = useParticipationStatusMap().get(participation.status)!
  const { t } = useTranslation()
  const {
    data: detail,
    error: detailError,
    isLoading: detailLoading,
    mutate: retryDetail,
  } = api.game.useGameParticipationDetail(gameId, participation.id, OnceSWRConfig, expanded)

  return (
    <Accordion.Item value={participation.id.toString()}>
      <Box className={reviewClasses.participationHeader}>
        <Accordion.Control className={reviewClasses.participationControl}>
          <Group justify="space-between" wrap="nowrap" className={reviewClasses.participationRow}>
            <Group wrap="nowrap" miw={0} maw="100%">
              <Avatar
                alt={t('account.content.avatar_alt', '{{user}} avatar', { user: participation.teamName })}
                src={participation.teamAvatar}
              >
                {participation.teamName.slice(0, 1) || 'T'}
              </Avatar>
              <Box miw={0} style={{ flex: 1, minWidth: 0 }}>
                <ScrollingText text={participation.teamName} fw={500} maw={320} />
                <Text size="sm" c="dimmed">
                  {t('admin.content.games.review.participation.team_id', 'Team #{{id}}', {
                    id: participation.teamId,
                  })}
                </Text>
              </Box>
            </Group>
            <Group wrap="nowrap" justify="space-between" className={reviewClasses.participationMeta}>
              <Box maw="100%">
                {hasDivisions && participation.status !== ParticipationStatus.Rejected && (
                  <Text fz="sm" fw="bold" truncate>
                    {divisionName ?? t('admin.content.games.review.participation.no_division')}
                  </Text>
                )}
                <Text size="sm" c="dimmed" fw="bold">
                  {t('admin.content.games.review.participation.stats', {
                    count: participation.registeredMemberCount,
                    total: participation.teamMemberCount,
                  })}
                </Text>
              </Box>
              <Center miw="5.5em">
                <Badge color={part.color}>{part.title}</Badge>
              </Center>
            </Group>
          </Group>
        </Accordion.Control>
        <Group gap={4} wrap="nowrap" className={reviewClasses.participationActions}>
          {hasDivisions && participation.status !== ParticipationStatus.Rejected && (
            <ActionIcon
              size="md"
              onClick={(event) => {
                event.stopPropagation()
                onEditDiv()
              }}
              disabled={disabled}
              aria-label={t('admin.button.games.review.edit_division', 'Edit division')}
            >
              <Icon path={mdiPencil} size={0.6} aria-hidden />
            </ActionIcon>
          )}
          <ParticipationStatusControl
            mx={0}
            miw={0}
            disabled={disabled}
            participation={participation}
            setParticipation={setParticipation}
          />
        </Group>
      </Box>
      <Accordion.Panel>
        <Box
          role="region"
          aria-label={t('admin.content.games.review.participation.roster', '{{team}} roster', {
            team: participation.teamName,
          })}
        >
          {detailLoading && <LoadingState label={t('common.content.loading', 'Loading roster…')} showLabel />}
          {detailError && (
            <StatusAlert
              tone="error"
              title={t('common.error.fetch_failed', 'Could not load roster')}
              action={
                <Button size="xs" variant="default" onClick={() => void retryDetail()}>
                  {t('common.button.retry', 'Retry')}
                </Button>
              }
            />
          )}
          {!detailError && detail && detail.members.length === 0 && (
            <Text c="dimmed" role="status">
              {t('admin.content.games.review.participation.no_members', 'This team has no roster members.')}
            </Text>
          )}
          {!detailError && detail && detail.members.length > 0 && (
            <Stack gap={0}>
              {detail.members.map((member) => (
                <MemberItem key={member.userId} user={member} />
              ))}
            </Stack>
          )}
        </Box>
      </Accordion.Panel>
    </Accordion.Item>
  )
}

const PART_NUM_PER_PAGE = 10

const GameTeamReview: FC = () => {
  const navigate = useNavigate()
  const { id } = useParams()
  const numId = parseInt(id ?? '-1', 10)
  const { t } = useTranslation()

  const [disabled, setDisabled] = useState(false)
  const [selectedStatus, setSelectedStatus] = useState<ParticipationStatus | null>(null)
  const [selectedDivisionId, setSelectedDivisionId] = useState<string | null>(null)
  const [search, setSearch] = useInputState('')
  const [debouncedSearch] = useDebouncedValue(search.trim(), 300)
  const [activePage, setPage] = useState(1)
  const [openedParticipation, setOpenedParticipation] = useState<string | null>(null)
  const [divModalOpened, setDivModalOpened] = useState(false)
  const [curParticipation, setCurParticipation] = useState<ParticipationReviewSummaryModel | null>(null)
  const participationStatusMap = useParticipationStatusMap()

  const { data: divisions } = api.edit.useEditGetDivisions(numId, OnceSWRConfig, numId > 0)
  const participationQuery = useMemo(
    () => ({
      count: PART_NUM_PER_PAGE,
      skip: (activePage - 1) * PART_NUM_PER_PAGE,
      status: selectedStatus ?? undefined,
      divisionId: selectedDivisionId ? parseInt(selectedDivisionId, 10) : undefined,
      search: debouncedSearch || undefined,
    }),
    [activePage, debouncedSearch, selectedDivisionId, selectedStatus]
  )
  const {
    data: participationPage,
    error: participationError,
    mutate: mutateParticipationPage,
  } = api.game.useGameParticipationPage(numId, participationQuery, OnceSWRConfig, numId > 0)

  const participations = participationPage?.data
  const totalCount = participationPage?.total ?? 0
  const totalPages = Math.max(1, Math.ceil(totalCount / PART_NUM_PER_PAGE))

  const divisionNameMap = useMemo(() => {
    const map = new Map<number, string>()
    divisions?.forEach((division) => {
      map.set(division.id, division.name && division.name.trim().length > 0 ? division.name : `#${division.id}`)
    })
    return map
  }, [divisions])

  const divisionSelectOptions = useMemo(
    () =>
      (divisions ?? [])
        .map((division) => ({
          value: division.id.toString(),
          label: divisionNameMap.get(division.id) ?? `#${division.id}`,
        }))
        .sort((a, b) => a.label.localeCompare(b.label)),
    [divisions, divisionNameMap]
  )

  const hasDivisions = (divisions?.length ?? 0) > 0

  const setParticipation = async (participationId: number, model: ParticipationEditModel) => {
    setDisabled(true)
    try {
      await api.admin.adminParticipation(participationId, model)
      await mutateParticipationPage()
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.participation.updated'),
        icon: <Icon path={mdiCheck} size={1} aria-hidden />,
      })
    } catch (err: any) {
      showErrorMsg(err, t)
    } finally {
      setDisabled(false)
    }
  }

  useEffect(() => {
    setPage(1)
    setOpenedParticipation(null)
  }, [selectedStatus, selectedDivisionId, debouncedSearch])

  useEffect(() => {
    setOpenedParticipation(null)
  }, [activePage])

  useEffect(() => {
    if (participationPage && activePage > totalPages) {
      setPage(totalPages)
    }
  }, [activePage, participationPage, totalPages])

  useEffect(() => {
    if (numId < 0) {
      showNotification({
        color: 'red',
        message: t('common.error.param_error'),
        icon: <Icon path={mdiClose} size={1} aria-hidden />,
      })
      navigate('/admin/games')
    }
  }, [navigate, numId, t])

  return (
    <WithGameEditTab
      headProps={{ justify: 'space-between' }}
      isLoading={(participationPage === undefined && !participationError) || (numId > 0 && divisions === undefined)}
      head={
        <Box component="search" w="100%" aria-label={t('admin.content.games.review.filters', 'Review filters')}>
          <Group align="flex-end" wrap="wrap" w="100%" className={reviewClasses.filterToolbar}>
            <SearchInput
              className={reviewClasses.searchInput}
              label={t('admin.placeholder.teams.search')}
              visibleLabel
              aria-controls="participation-review-results"
              placeholder={t('team.label.name')}
              value={search}
              onChange={setSearch}
              maxLength={100}
            />
            <Group gap="sm" align="flex-end" wrap="wrap" className={reviewClasses.filterGroup}>
              {divisionSelectOptions.length > 0 && (
                <Select
                  label={t('admin.label.games.review.division_filter', 'Filter by division')}
                  placeholder={t('admin.content.show_all')}
                  clearable
                  data={divisionSelectOptions}
                  value={selectedDivisionId}
                  onChange={setSelectedDivisionId}
                />
              )}
              <Select
                label={t('admin.label.games.review.status_filter', 'Filter by participation status')}
                placeholder={t('admin.content.show_all')}
                clearable
                data={Array.from(participationStatusMap, (value) => ({ value: value[0], label: value[1].title }))}
                value={selectedStatus}
                onChange={(value) => setSelectedStatus(value as ParticipationStatus | null)}
              />
              <Button
                variant="default"
                disabled={!search && !selectedDivisionId && !selectedStatus}
                onClick={() => {
                  setSearch('')
                  setSelectedDivisionId(null)
                  setSelectedStatus(null)
                }}
              >
                {t('common.workspace.reset_filters')}
              </Button>
            </Group>
          </Group>
        </Box>
      }
    >
      {participationPage && (
        <Text size="sm" c="dimmed" role="status" aria-live="polite" className={reviewClasses.resultStatus}>
          {t('admin.content.games.review.result_count', { count: totalCount })}
        </Text>
      )}
      <ScrollArea
        {...tableScrollProps}
        id="participation-review-results"
        className={reviewClasses.results}
        viewportProps={{
          role: 'region',
          tabIndex: 0,
          'aria-label': t('admin.content.games.review.title', 'Team participation review'),
        }}
      >
        {participationError ? (
          <StatusAlert
            tone="error"
            title={t('common.error.fetch_failed', 'Could not load participations')}
            action={
              <Button size="xs" variant="default" onClick={() => void mutateParticipationPage()}>
                {t('common.button.retry', 'Retry')}
              </Button>
            }
          />
        ) : participations && participations.length === 0 ? (
          <Empty
            bordered
            title={t('admin.content.games.review.empty.title')}
            description={t('admin.content.games.review.empty.description')}
          />
        ) : (
          <Accordion
            value={openedParticipation}
            onChange={setOpenedParticipation}
            variant="contained"
            chevronPosition="left"
            classNames={classes}
            className={classes.root}
          >
            {participations?.map((participation) => (
              <ParticipationItem
                key={participation.id}
                gameId={numId}
                participation={participation}
                expanded={openedParticipation === participation.id.toString()}
                disabled={disabled}
                onEditDiv={() => {
                  if (!hasDivisions) return
                  setCurParticipation(participation)
                  setDivModalOpened(true)
                }}
                setParticipation={setParticipation}
                hasDivisions={hasDivisions}
                divisionName={participation.divisionId ? divisionNameMap.get(participation.divisionId) : null}
              />
            ))}
          </Accordion>
        )}
      </ScrollArea>
      {totalPages > 1 && (
        <ResultPagination
          value={activePage}
          onChange={setPage}
          total={totalPages}
          label={t('admin.tab.games.review')}
        />
      )}
      {hasDivisions && curParticipation && (
        <ParticipationDivisionEditModal
          title={t('admin.content.games.review.edit_division')}
          opened={divModalOpened}
          divisions={divisions ?? []}
          participateId={curParticipation.id}
          currentDivisionId={curParticipation.divisionId ?? null}
          setParticipation={setParticipation}
          onClose={() => {
            setDivModalOpened(false)
            setCurParticipation(null)
          }}
        />
      )}
    </WithGameEditTab>
  )
}

export default GameTeamReview
