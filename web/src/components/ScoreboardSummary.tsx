import { Avatar, Progress } from '@mantine/core'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { Metric } from '@Components/ui/Metric'
import { visibleChallengeSolveProgress } from '@Utils/challengeProgress'
import type { ScoreboardItem } from '@Api'
import classes from '@Styles/ScoreboardItemModal.module.css'

interface TeamProps {
  item?: ScoreboardItem | null
}

// Mantine wraps the modal title in an h2. Keep its contents phrasing-only.
export const ScoreboardTitle: FC<TeamProps & { divisionMap: Map<number, string> }> = ({ item, divisionMap }) => {
  const { t } = useTranslation()
  const team = item?.name ?? t('game.label.score_table.team')
  const bio = item?.bio || t('team.placeholder.bio')
  const division = item?.divisionId
    ? (divisionMap.get(item.divisionId) ?? t('common.placeholder.unknown_division', 'Unknown'))
    : null

  return (
    <span className={classes.titleGroup}>
      <Avatar component="span" alt="" aria-hidden="true" src={item?.avatar} size={44} radius="md">
        {team.slice(0, 1)}
      </Avatar>
      <span className={classes.infoWrap}>
        <span className={classes.nameRow}>
          <span className={classes.teamName} title={team}>
            {team}
          </span>
          {division && (
            <span className={classes.divisionBadge} title={division}>
              {division}
            </span>
          )}
        </span>
        <span className={classes.bioText} title={bio}>
          {bio}
        </span>
      </span>
    </span>
  )
}

interface SummaryProps extends TeamProps {
  challengeCount: number
  member?: { score: number; solved: number; bloods: number }
}

export const ScoreboardSummary: FC<SummaryProps> = ({ item, challengeCount, member }) => {
  const { t } = useTranslation()
  const solved = member?.solved ?? item?.solvedCount ?? 0
  const fraction = `${solved} / ${challengeCount}`
  const progressLabel = t('game.label.score_table.solved_count', 'Solved')

  return (
    <div className={classes.summary}>
      <div className={classes.metrics}>
        {!member && <Metric label={t('game.label.score_table.rank_total')} value={item?.rank || '—'} />}
        {!member && !!item?.divisionId && (
          <Metric label={t('game.label.score_table.rank_division')} value={item.divisionRank || '—'} />
        )}
        <Metric label={t('game.label.score_table.score')} value={member?.score ?? item?.score ?? '—'} />
        <Metric label={t('game.label.score_table.solved_count')} value={fraction} />
        {member && member.bloods > 0 && (
          <Metric label={t('game.label.score_table.bloods', 'Bloods')} value={member.bloods} color="orange" />
        )}
        {member && (
          <Metric
            label={t('game.label.score_table.contribution', 'Contribution')}
            value={item?.score ? `${Math.round((member.score / item.score) * 100)}%` : '—'}
          />
        )}
      </div>
      <Progress
        size="sm"
        value={visibleChallengeSolveProgress(solved, challengeCount)}
        color="var(--app-action-fill)"
        aria-label={`${progressLabel} ${fraction}`}
      />
    </div>
  )
}
