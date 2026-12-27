import { Button, Center, Group, SimpleGrid, Stack, Text, Title } from '@mantine/core'
import { mdiAccountMultiplePlus, mdiClose, mdiHumanGreetingVariant } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { PageHeader } from '@Components/PageHeader'
import { TeamCard } from '@Components/TeamCard'
import { TeamCreateModal } from '@Components/TeamCreateModal'
import { TeamEditModal } from '@Components/TeamEditModal'
import { TeamJoinModal } from '@Components/TeamJoinModal'
import { WithNavBar } from '@Components/WithNavbar'
import { WithRole } from '@Components/WithRole'
import { usePlayerGuide } from '@Components/guide/PlayerGuide'
import { LoadingState } from '@Components/ui/LoadingState'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { teamPageCount } from '@Utils/TeamPaging'
import { teamLimitReached } from '@Utils/TeamPolicy'
import { useIsMobile } from '@Utils/ThemeOverride'
import { useConfig } from '@Hooks/useConfig'
import { usePageTitle } from '@Hooks/usePageTitle'
import { useTeams, useUser } from '@Hooks/useUser'
import { Role, TeamInfoModel } from '@Api'
import classes from '@Styles/Teams.module.css'

const Teams: FC = () => {
  const { user, error: userError, mutate: mutateUser } = useUser()
  const [page, setPage] = useState(1)
  const { teams, mutate: mutateTeams, error: teamsError } = useTeams(page)
  const [pages, setPages] = useState(1)
  useEffect(() => {
    if (!teams) return
    if (page > 1 && teams.length === 0) {
      setPage(1)
      return
    }
    setPages(teamPageCount(teams[0]?.totalTeams))
  }, [page, teams])
  const { config } = useConfig()
  const { preferences: guidePreferences, completeTeamSetup } = usePlayerGuide()

  const [searchParams, setSearchParams] = useSearchParams()
  // URLSearchParams already decodes the value. Keep the invite until the
  // dialog closes: changing this query retires the route and its form state.
  const [joinOpened, setJoinOpened] = useState(() => Boolean(searchParams.get('join')))
  const [joinTeamCode, setJoinTeamCode] = useState(() => searchParams.get('join') ?? '')

  const closeJoin = () => {
    setJoinTeamCode('')
    setJoinOpened(false)
    if (searchParams.has('join')) {
      const next = new URLSearchParams(searchParams)
      next.delete('join')
      setSearchParams(next, { replace: true })
    }
  }

  const [createOpened, setCreateOpened] = useState(false)
  const [editOpened, setEditOpened] = useState(false)

  const [editTeam, setEditTeam] = useState<TeamInfoModel | null>(null)

  useEffect(() => {
    if ((teams?.length ?? 0) > 0 && guidePreferences.activeTourStep === 'team') completeTeamSetup()
  }, [completeTeamSetup, guidePreferences.activeTourStep, teams?.length])

  const allowTeamCreation = config.allowTeamCreation !== false
  const { totalTeams, maxTeamsPerUser } = teams?.[0] ?? {}
  const atTeamLimit = teamLimitReached(totalTeams, maxTeamsPerUser)

  const isMobile = useIsMobile()

  const { t } = useTranslation()
  const membershipNotice = atTeamLimit ? t('team.content.membership_limit', { limit: maxTeamsPerUser }) : undefined

  usePageTitle(t('team.title.index'))

  const onEditTeam = (team: TeamInfoModel) => {
    setEditTeam(team)
    setEditOpened(true)
  }

  const teamActions = (
    <Group gap="sm" className={classes.headerActions}>
      {totalTeams !== undefined && maxTeamsPerUser !== undefined && (
        <Text size="sm" c="dimmed">
          {t('team.title.index')} · {totalTeams} / {maxTeamsPerUser}
        </Text>
      )}
      <Button
        leftSection={<Icon path={mdiHumanGreetingVariant} size={1} />}
        variant="default"
        disabled={atTeamLimit}
        onClick={() => setJoinOpened(true)}
        data-guide="team-join"
      >
        {t('team.button.join')}
      </Button>
      {allowTeamCreation && (
        <Button
          leftSection={<Icon path={mdiAccountMultiplePlus} size={1} />}
          disabled={atTeamLimit}
          onClick={() => setCreateOpened(true)}
          data-guide="team-create"
        >
          {t('team.button.create')}
        </Button>
      )}
    </Group>
  )

  return (
    <WithNavBar>
      <WithRole requiredRole={Role.User}>
        <Stack pt="md">
          <PageHeader
            eyebrow={t('team.content.workspace', 'Your workspace')}
            title={t('team.title.index')}
            description={
              allowTeamCreation
                ? t('team.content.index_description', 'Create a team, join with an invite, and manage your roster.')
                : t(
                    'team.content.index_description_organizer_managed',
                    'Join a team with an organizer-provided invite and manage your roster.'
                  )
            }
            // Always here, so nothing moves when the team list arrives.
            actions={teamActions}
          />
          {membershipNotice && (
            <Text size="sm" role="status">
              {membershipNotice}
            </Text>
          )}
          {teamsError || userError ? (
            <Center className={classes.stateSection}>
              <Stack align="center" gap="md" className={classes.errorCard} role="alert">
                <span className={classes.errorIcon} aria-hidden="true">
                  <Icon path={mdiClose} size={1.6} />
                </span>
                <Title order={2} ta="center" style={{ wordBreak: 'break-word', hyphens: 'auto' }}>
                  {t('team.content.load_failed.title', 'Failed to load teams')}
                </Title>
                <Text size="sm" c="dimmed" ta="center" style={{ wordBreak: 'break-word', hyphens: 'auto' }}>
                  {t(
                    'team.content.load_failed.hint',
                    'Something went wrong while loading your teams. Please try again.'
                  )}
                </Text>
                <Button
                  variant="default"
                  onClick={() => {
                    mutateTeams()
                    mutateUser()
                  }}
                >
                  {t('common.button.retry', 'Retry')}
                </Button>
              </Stack>
            </Center>
          ) : teams && user ? (
            teams.length > 0 ? (
              <SimpleGrid cols={isMobile ? 1 : 2} spacing="xl" p={isMobile ? 'sm' : '2rem'} w="100%">
                {teams.map((t) => (
                  <TeamCard
                    key={t.id}
                    team={t}
                    isCaptain={t.members?.some((m) => m?.captain && m.id === user?.userId) ?? false}
                    onEdit={() => onEditTeam(t)}
                  />
                ))}
              </SimpleGrid>
            ) : (
              <Center className={classes.stateSection}>
                <div className={classes.emptyCard}>
                  <Empty
                    bordered
                    mdiPath={mdiAccountMultiplePlus}
                    title={t('team.content.no_team.title')}
                    description={
                      allowTeamCreation
                        ? t('team.content.no_team.hint')
                        : t(
                            'team.content.no_team.organizer_managed',
                            'Your organizer creates teams. Use the invitation code they provide to join yours.'
                          )
                    }
                  />
                </div>
              </Center>
            )
          ) : (
            <Center className={classes.stateSection}>
              <LoadingState label={t('team.content.loading', 'Loading teams…')} showLabel />
            </Center>
          )}
          {pages > 1 && (
            <ResultPagination label={t('team.title.index')} value={page} total={pages} onChange={setPage} />
          )}
        </Stack>

        <TeamJoinModal
          opened={joinOpened}
          title={t('team.button.join')}
          code={joinTeamCode}
          membershipNotice={membershipNotice}
          onCodeChange={setJoinTeamCode}
          onClose={closeJoin}
          mutate={mutateTeams}
          onTeamReady={completeTeamSetup}
          enableBrowserFingerprint={config.enableBrowserFingerprint}
          apiPublicKey={config.apiPublicKey}
        />

        {allowTeamCreation && (
          <TeamCreateModal
            opened={createOpened}
            title={t('team.button.create')}
            onClose={() => setCreateOpened(false)}
            mutate={mutateTeams}
            onTeamReady={completeTeamSetup}
          />
        )}

        <TeamEditModal
          opened={editOpened}
          title={t('team.button.edit')}
          onClose={() => setEditOpened(false)}
          team={editTeam}
          isCaptain={editTeam?.members?.some((m) => m?.captain && m.id === user?.userId) ?? false}
          teams={teams}
          mutateTeams={mutateTeams}
        />
      </WithRole>
    </WithNavBar>
  )
}

export default Teams
