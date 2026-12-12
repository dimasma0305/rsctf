import { Card, Group, Image, Progress, Skeleton, Text, Title } from '@mantine/core'
import { mdiArrowRight, mdiCalendarBlankOutline, mdiChevronRight } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { EventSummit } from '@Components/EventSummit'
import { GameStatus, getGameStatusLabel } from '@Components/GameCard'
import { useLanguage } from '@Utils/I18n'
import { toLimitTag, useGameStatus } from '@Hooks/useGame'
import { BasicGameInfoModel } from '@Api'
import classes from '@Styles/RecentGame.module.css'

export interface RecentGameProps {
  game: BasicGameInfoModel
  featured?: boolean
  accepted?: boolean
}

export const RecentGameSkeleton: FC<{ featured?: boolean }> = ({ featured }) => (
  <Skeleton className={featured ? classes.featuredSkeleton : classes.rowSkeleton} radius="md" aria-hidden="true" />
)

export const RecentGame: FC<RecentGameProps> = ({ game, featured = false, accepted = false }) => {
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const { startTime, endTime, status, progress, total } = useGameStatus(game)
  const live = status === GameStatus.OnGoing
  const play = live && accepted
  const date = (status === GameStatus.Coming ? startTime : endTime).locale(locale)
  const time = date.format('MMM D · LT')
  const schedule =
    status === GameStatus.Coming
      ? t('game.content.starts_compact', 'Starts {{time}}', { time })
      : status === GameStatus.Ended
        ? t('game.content.ended_compact', 'Ended {{time}}', { time })
        : t('game.content.ends_compact', 'Ends {{time}}', { time })

  return (
    <Card
      component={Link}
      to={play ? `/games/${game.id}/challenges` : `/games/${game.id}`}
      withBorder
      className={classes.card}
      data-featured={featured || undefined}
      data-live={live || undefined}
    >
      <div className={classes.visual} aria-hidden="true">
        {game.poster ? (
          <Image src={game.poster} alt="" />
        ) : featured ? (
          <EventSummit />
        ) : total > 0 ? (
          <div className={classes.date}>
            <span>{date.format('MMM')}</span>
            <strong>{date.format('DD')}</strong>
          </div>
        ) : (
          <Icon path={mdiCalendarBlankOutline} size={1} aria-hidden="true" />
        )}
      </div>
      <div className={classes.copy}>
        <Group gap="xs">
          <span className={classes.status}>{getGameStatusLabel(t, status)}</span>
          <Text size="xs" c="dimmed">
            {toLimitTag(t, game.limit)}
          </Text>
        </Group>
        <Title order={3} className={classes.title}>
          {game.title || t('game.content.recent_games.untitled', 'Untitled game')}
        </Title>
        {total > 0 && (
          <time className={classes.meta} dateTime={date.toISOString()}>
            {featured && <Icon path={mdiCalendarBlankOutline} size={0.72} aria-hidden="true" />}
            {schedule}
          </time>
        )}
        {featured && (
          <span className={classes.next}>
            {play ? t('interface.home.open_challenges') : t('interface.home.open_event')}
            <Icon path={mdiArrowRight} size={0.78} aria-hidden="true" />
          </span>
        )}
      </div>
      {!featured && <Icon path={mdiChevronRight} size={0.85} aria-hidden="true" className={classes.chevron} />}
      {live && (
        <Progress
          className={classes.progress}
          value={progress}
          size={4}
          radius={0}
          aria-label={t('game.content.event_progress', 'Event progress: {{value}}%', { value: Math.round(progress) })}
        />
      )}
    </Card>
  )
}
