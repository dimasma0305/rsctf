import { Group, Select, Text } from '@mantine/core'
import { mdiCheckCircleOutline, mdiCircleOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { memo, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { DisclosureNeededBadge } from '@Components/DisclosureNeededBadge'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { flagProgressText } from '@Utils/FlagProgress'
import { useChallengeCategoryLabelMap } from '@Utils/Shared'
import { ChallengeType, type ChallengeInfo, type FlagProgress } from '@Api'
import classes from './Competition.module.css'
import { challengePage, isLiveChallenge, type ChallengeSort } from './model'

export const ChallengeList = memo(
  ({
    challenges,
    solvedIds,
    progressById,
    disclosurePendingIds,
    selectedId,
    challengeHref,
    sort,
  }: {
    challenges: ChallengeInfo[]
    solvedIds: ReadonlySet<number>
    progressById?: ReadonlyMap<number, FlagProgress>
    /** Solved challenges that still need an AI chat disclosure. */
    disclosurePendingIds?: ReadonlySet<number>
    selectedId?: number
    challengeHref: (challenge: ChallengeInfo) => string
    sort: ChallengeSort
  }) => {
    const { t } = useTranslation()
    const categories = useChallengeCategoryLabelMap()
    const [page, setPage] = useState(1)
    const [pageSize, setPageSize] = useState(10)
    const result = challengePage(challenges, page, pageSize)
    const identity = challenges.map((challenge) => challenge.id).join(',')
    useEffect(() => {
      setPage(1)
    }, [identity, sort, pageSize])

    return (
      <section aria-label={t('game.arena.list', 'List')} data-challenge-list data-motion="page">
        <div className={classes.listFrame}>
          <table className={classes.table}>
            <caption className={classes.srOnly}>{t('game.label.challenge_results', 'Challenge list')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('game.arena.challenge', 'Challenge')}</th>
                <th scope="col" className={classes.number}>
                  {t('game.arena.points', 'Points')}
                </th>
                <th scope="col" className={classes.number}>
                  {t('game.arena.solves', 'Solves')}
                </th>
                <th scope="col">{t('game.arena.status', 'Status')}</th>
              </tr>
            </thead>
            <tbody>
              {result.items.map((challenge) => {
                const solved = solvedIds.has(challenge.id)
                const progress = flagProgressText(progressById?.get(challenge.id))
                const category = categories.get(challenge.category)
                const mode =
                  challenge.type === ChallengeType.KingOfTheHill
                    ? 'KoTH'
                    : challenge.type === ChallengeType.AttackDefense
                      ? 'A&D'
                      : 'Jeopardy'
                return (
                  <tr key={challenge.id} data-selected={challenge.id === selectedId || undefined}>
                    <th scope="row">
                      <Link
                        to={challengeHref(challenge)}
                        preventScrollReset
                        className={classes.listName}
                        data-challenge-row={challenge.id}
                        data-guide="challenge-card"
                        aria-current={challenge.id === selectedId ? 'true' : undefined}
                      >
                        <span>{challenge.title}</span>
                        <small>
                          {category?.name ?? challenge.category} · {mode}
                          {!isLiveChallenge(challenge) && (
                            <span className={classes.mobileSolves}>
                              {' '}
                              · {t('game.arena.solve_count', '{{count}} solves', { count: challenge.solved })}
                            </span>
                          )}
                        </small>
                      </Link>
                    </th>
                    <td className={classes.number}>
                      {isLiveChallenge(challenge) ? t('game.arena.live', 'Live') : challenge.score}
                    </td>
                    <td className={classes.number}>{isLiveChallenge(challenge) ? '—' : challenge.solved}</td>
                    <td>
                      <span className={classes.status} data-solved={solved || undefined}>
                        <Icon path={solved ? mdiCheckCircleOutline : mdiCircleOutline} size={0.8} aria-hidden="true" />
                        <span>
                          {progress
                            ? t('challenge.flags.short', '{{progress}} flags', { progress })
                            : solved
                              ? t('common.workspace.solved', 'Solved')
                              : t('game.arena.available', 'Available')}
                        </span>
                      </span>
                      {disclosurePendingIds?.has(challenge.id) && <DisclosureNeededBadge />}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
        <Group justify="space-between" mt="sm" gap="xs">
          <Text size="xs" c="dimmed">
            {t('game.arena.page_count', '{{from}}–{{to}} of {{total}}', {
              from: challenges.length ? (result.current - 1) * pageSize + 1 : 0,
              to: Math.min(result.current * pageSize, challenges.length),
              total: challenges.length,
            })}
          </Text>
          <ResultPagination
            label={t('challenge.catalog.pagination', 'Challenge result pages')}
            total={result.pages}
            value={result.current}
            onChange={setPage}
          />
          <Select
            aria-label={t('game.arena.page_size', 'Challenges per page')}
            w={90}
            size="xs"
            value={String(pageSize)}
            allowDeselect={false}
            data={['10', '25', '50']}
            onChange={(value) => setPageSize(Number(value) || 10)}
          />
        </Group>
      </section>
    )
  }
)
