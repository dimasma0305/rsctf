import { Badge, Button, Divider, Group, Stack, Text } from '@mantine/core'
import { useClipboard } from '@mantine/hooks'
import { mdiCalendarClock, mdiFlagOutline, mdiLinkVariant } from '@mdi/js'
import dayjs from 'dayjs'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { RequestError } from '@Components/RequestError'
import { ChallengeCreateModal } from '@Components/admin/ChallengeCreateModal'
import { SimpleChallengeTest } from '@Components/admin/SimpleChallengeTest'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { SectionCard } from '@Components/ui/SectionCard'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api, { ChallengeInfoModel, ChallengeType } from '@Api'

export default function GameSetup() {
  const id = Number(useParams().id)
  const { t } = useTranslation()
  const game = api.edit.useEditGetGame(id, OnceSWRConfig)
  const challenges = api.edit.useEditGetGameChallenges(id, OnceSWRConfig)
  const [creating, setCreating] = useState(false)
  const [testing, setTesting] = useState<ChallengeInfoModel | null>(null)
  const clipboard = useClipboard()
  const root = `/admin/games/${id}`
  const failed = game.error || challenges.error
  const loading = !failed && (!game.data || !challenges.data)
  const list = challenges.data ?? []
  const enabled = list.filter((challenge) => challenge.isEnabled).length
  return (
    <WithGameEditTab isLoading={loading} eventTitle={failed ? undefined : game.data?.title}>
      {failed ? (
        <RequestError name={t('common.label.game')} onRetry={() => Promise.all([game.mutate(), challenges.mutate()])} />
      ) : (
        <Stack gap="md">
          <SectionCard
            icon={mdiCalendarClock}
            title={t('admin.organizer.schedule')}
            actions={
              <Button component={Link} to={`${root}/info`} variant="default">
                {t('admin.easy.schedule', 'Change game name or dates')}
              </Button>
            }
          >
            {game.data && (
              <Group gap="sm">
                <Text size="sm">
                  {dayjs(game.data.start).format('ll LT')} – {dayjs(game.data.end).format('ll LT')} · UTC
                  {dayjs(game.data.start).format('Z')}
                </Text>
                <Badge color="gray" variant="outline" tt="none">
                  {t(game.data.hidden ? 'admin.readiness.hidden' : 'admin.readiness.public')}
                </Badge>
              </Group>
            )}
          </SectionCard>
          <SectionCard
            icon={mdiFlagOutline}
            title={t('admin.tab.games.challenges')}
            description={
              list.length
                ? t('admin.organizer.progress', { enabled, total: list.length })
                : t('admin.easy.step1_hint', 'Write a question, choose its answer, and set the points.')
            }
            actions={
              <Button
                color={list.length ? undefined : ACTION_COLORS.positive}
                variant={list.length ? 'default' : 'filled'}
                onClick={() => setCreating(true)}
              >
                {t('admin.button.challenges.new')}
              </Button>
            }
          >
            {list.map((challenge) => (
              <Group key={challenge.id} justify="space-between" gap="xs">
                <Group gap="xs" miw={0}>
                  <Text fw={550} size="sm" style={{ overflowWrap: 'anywhere' }}>
                    {challenge.title}
                  </Text>
                  <Badge
                    tt="none"
                    variant="light"
                    color={challenge.isEnabled ? ACTION_COLORS.positive : ACTION_COLORS.neutral}
                  >
                    {t(challenge.isEnabled ? 'admin.organizer.enabled' : 'admin.organizer.disabled')}
                  </Badge>
                </Group>
                <Group gap="xs">
                  {challenge.type === ChallengeType.StaticAttachment && (
                    <Button
                      variant="default"
                      aria-label={t('admin.organizer.test', { title: challenge.title })}
                      onClick={() => setTesting(challenge)}
                    >
                      {t('admin.easy.test', 'Try answer')}
                    </Button>
                  )}
                  <Button
                    variant="default"
                    component={Link}
                    aria-label={t('admin.organizer.edit', { title: challenge.title })}
                    to={`${root}/challenges/${challenge.id}`}
                  >
                    {t('admin.easy.edit', 'Edit challenge')}
                  </Button>
                </Group>
              </Group>
            ))}
            {list.length > 0 && (
              <>
                <Divider />
                <Group gap="sm">
                  <Button component={Link} to={`${root}/challenges`} variant={enabled ? 'default' : 'filled'}>
                    {t('admin.organizer.manage')}
                  </Button>
                  <Button variant={enabled ? 'filled' : 'default'} component={Link} to={`${root}/readiness`}>
                    {t('admin.easy.check', 'Check game readiness')}
                  </Button>
                </Group>
              </>
            )}
          </SectionCard>
          <SectionCard icon={mdiLinkVariant} title={t('admin.organizer.share')}>
            <Text>
              {t(
                'admin.easy.step3_hint',
                'Players open this link, sign in, and choose their team. Check the dates and team approval settings before inviting everyone.'
              )}
            </Text>
            {game.data?.hidden && (
              <StatusAlert tone="info">
                {t('admin.easy.unlisted', 'This game is unlisted. Anyone with its link can still open it.')}
              </StatusAlert>
            )}
            <Group>
              <Text component="span" size="sm" style={{ overflowWrap: 'anywhere', userSelect: 'all' }}>
                {window.location.origin}/games/{id}
              </Text>
              <Button variant="default" onClick={() => clipboard.copy(`${window.location.origin}/games/${id}`)}>
                {clipboard.copied ? t('admin.easy.copied', 'Copied!') : t('admin.easy.copy', 'Copy game link')}
              </Button>
            </Group>
          </SectionCard>
        </Stack>
      )}
      <ChallengeCreateModal
        title={t('admin.button.challenges.new')}
        opened={creating}
        onClose={() => setCreating(false)}
        returnToSetup
        onAddChallenge={() => void challenges.mutate()}
      />
      {testing?.id && (
        <SimpleChallengeTest
          gameId={id}
          challengeId={testing.id}
          opened
          onClose={() => setTesting(null)}
          onEnabled={() => void challenges.mutate()}
        />
      )}
    </WithGameEditTab>
  )
}
