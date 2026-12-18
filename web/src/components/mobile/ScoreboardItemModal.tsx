import { Center, LoadingOverlay, Modal, Stack, Table, Text } from '@mantine/core'
import dayjs from 'dayjs'
import { FC, useMemo } from 'react'
import React from 'react'
import { useTranslation } from 'react-i18next'
import type { ScoreboardItemModalProps } from '@Components/ScoreboardItemModal'
import { ScoreboardSummary, ScoreboardTitle } from '@Components/ScoreboardSummary'
import { ScrollingText } from '@Components/ScrollingText'
import { TeamRadarMap } from '@Components/charts/TeamRadarMap'
import { TableViewport } from '@Components/ui/TableViewport'
import { flagProgressText } from '@Utils/FlagProgress'
import { useLanguage } from '@Utils/I18n'
import { filterJeopardyChallenges } from '@Utils/scoreboard'
import { ChallengeInfo } from '@Api'
import modalClasses from '@Styles/ScoreboardItemModal.module.css'
import tableClasses from '@Styles/Table.module.css'

export const MobileScoreboardItemModal: FC<ScoreboardItemModalProps> = React.memo((props) => {
  const { item, scoreboard, divisionMap, bloodBonusMap: _bloodBonusMap, ...modalProps } = props
  const { t } = useTranslation()
  const { locale } = useLanguage()

  // Jeopardy detail — exclude A&D/KotH (they have their own boards).
  const challenges = filterJeopardyChallenges(scoreboard?.challenges)
  const challengeIdMap = useMemo(() => {
    if (!challenges) return new Map<number, ChallengeInfo>()
    return Object.keys(challenges).reduce((map, key) => {
      challenges[key].forEach((challenge) => {
        map.set(challenge.id!, challenge)
      })
      return map
    }, new Map<number, ChallengeInfo>())
  }, [challenges])

  const challengeCount = challenges
    ? Object.values(challenges).reduce((sum, list) => sum + list.length, 0)
    : (scoreboard?.challengeCount ?? 0)
  const indicator = useMemo(() => {
    if (!challenges) return []
    return Object.keys(challenges).map((cate) => ({
      name: cate,
      scoreSum: challenges[cate].reduce((sum, chal) => sum + (!chal.solved ? 0 : chal.score!), 0),
      max: 1,
    }))
  }, [challenges])

  const values = useMemo(() => {
    if (!indicator || !item?.solvedChallenges) return []
    return indicator.map((ind) => {
      const solvedChallenges = item.solvedChallenges!.filter(
        (chal) => challengeIdMap.get(chal.id!)?.category === ind.name
      )
      const cateScore = solvedChallenges.reduce((sum, chal) => sum + chal.score!, 0)
      return ind.scoreSum > 0 ? Math.min(cateScore / ind.scoreSum, 1) : 0
    })
  }, [indicator, item?.solvedChallenges, challengeIdMap])

  const sortedSolvedChallenges = useMemo(() => {
    if (!item?.solvedChallenges) return []
    return item.solvedChallenges.slice().sort((a, b) => dayjs(b.time).diff(dayjs(a.time)))
  }, [item?.solvedChallenges])

  return (
    <Modal
      {...modalProps}
      classNames={{ header: modalClasses.header, title: modalClasses.titleBar }}
      title={<ScoreboardTitle item={item} divisionMap={divisionMap} />}
    >
      <Stack align="center" gap="xs">
        <Stack w="100%" miw={0}>
          <Center h="14rem">
            <LoadingOverlay visible={!indicator || !values} />
            {item && indicator && values && (
              <TeamRadarMap indicator={indicator} value={values} name={item?.name ?? ''} />
            )}
          </Center>
          <ScoreboardSummary item={item} challengeCount={challengeCount} />
        </Stack>
        {(item?.solvedChallenges?.length ?? 0) > 0 ? (
          <TableViewport
            label={t('game.label.score_table.solve_history', 'Solved challenge history')}
            h="12rem"
            w="100%"
          >
            <Table
              className={tableClasses.table}
              fz="sm"
              aria-label={t('game.label.score_table.solve_history', 'Solved challenge history')}
            >
              <Table.Thead>
                <Table.Tr>
                  <Table.Th scope="col">{t('common.label.challenge')}</Table.Th>
                  <Table.Th scope="col">{t('game.label.score_table.score')}</Table.Th>
                  <Table.Th scope="col">{t('common.label.time')}</Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody>
                {sortedSolvedChallenges &&
                  challengeIdMap &&
                  sortedSolvedChallenges.map((chal) => {
                    const info = challengeIdMap.get(chal.id!)
                    return (
                      <Table.Tr key={chal.id} ff="monospace">
                        <Table.Td>
                          <ScrollingText text={info?.title ?? ''} />
                          {flagProgressText(chal.flagProgress) && (
                            <Text size="xs">{flagProgressText(chal.flagProgress)} flags</Text>
                          )}
                        </Table.Td>
                        <Table.Td>{chal.score}</Table.Td>
                        <Table.Td>{dayjs(chal.time).locale(locale).format('SL HH:mm')}</Table.Td>
                      </Table.Tr>
                    )
                  })}
              </Table.Tbody>
            </Table>
          </TableViewport>
        ) : (
          <Text py="1rem" fw="bold">
            {t('game.placeholder.no_solved')}
          </Text>
        )}
      </Stack>
    </Modal>
  )
})
