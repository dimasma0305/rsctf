import { Button, Center, Group, Modal, ModalProps, Stack, Table, Text, useMantineTheme } from '@mantine/core'
import { mdiAccountOutline, mdiArrowLeft, mdiTrophyVariantOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ScoreboardSummary, ScoreboardTitle } from '@Components/ScoreboardSummary'
import { MemberContributionPie, MemberContributionPieProps } from '@Components/charts/MemberContributionPie'
import { TeamRadarMap, TeamRadarMapProps } from '@Components/charts/TeamRadarMap'
import { TableViewport } from '@Components/ui/TableViewport'
import { flagProgressText } from '@Utils/FlagProgress'
import { useLanguage } from '@Utils/I18n'
import { BloodsTypes, BonusLabel } from '@Utils/Shared'
import { filterJeopardyChallenges } from '@Utils/scoreboard'
import { ChallengeInfo, ScoreboardItem, ScoreboardModel, SubmissionType } from '@Api'
import modalClasses from '@Styles/ScoreboardItemModal.module.css'
import tableClasses from '@Styles/Table.module.css'
import { ScrollingText } from './ScrollingText'

export interface ScoreboardItemModalProps extends ModalProps {
  item?: ScoreboardItem | null
  divisionMap: Map<number, string>
  bloodBonusMap: Map<SubmissionType, BonusLabel>
  scoreboard?: ScoreboardModel
}

function calculateScoreRadar(
  challenges: Record<string, ChallengeInfo[]>,
  challengeIdMap: Map<number, ChallengeInfo>,
  item?: ScoreboardItem
): TeamRadarMapProps {
  const indicator =
    challenges &&
    Object.keys(challenges).map((cate) => ({
      name: cate,
      scoreSum: challenges[cate].reduce((sum, chal) => sum + (!chal.solved ? 0 : chal.score!), 0),
      max: 1,
    }))

  const value = indicator?.map((ind) => {
    const solvedChallenges = item?.solvedChallenges?.filter(
      (chal) => challengeIdMap?.get(chal.id!)?.category === ind.name
    )
    const cateScore = solvedChallenges?.reduce((sum, chal) => sum + chal.score!, 0) ?? 0
    // Guard the division: a category whose challenges total 0 points gives 0/0 = NaN,
    // which breaks the radar axis. Treat a zero-sum category as 0.
    return ind.scoreSum > 0 ? Math.min(cateScore / ind.scoreSum, 1) : 0
  })

  return { indicator, value, name: item?.name ?? '' }
}

function calculateMemberContribution(item?: ScoreboardItem): MemberContributionPieProps {
  const memberScores =
    item?.solvedChallenges?.reduce((acc, chal) => {
      const score = acc.get(chal.userName!) ?? 0
      acc.set(chal.userName!, score + chal.score!)
      return acc
    }, new Map<string, number>()) ?? new Map<string, number>()

  const data = Array.from(memberScores.entries()).map(([name, value]) => ({ name, value }))
  data.sort((a, b) => b.value - a.value)
  return { data }
}

export const ScoreboardItemModal: FC<ScoreboardItemModalProps> = (props) => {
  const { item, scoreboard, bloodBonusMap, divisionMap, ...modalProps } = props
  const { t } = useTranslation()
  const { locale } = useLanguage()
  const theme = useMantineTheme()

  // Jeopardy detail view — drop A&D/KotH so the radar, category list and the
  // solved-ratio denominator below all reflect jeopardy challenges only.
  const challenges = filterJeopardyChallenges(scoreboard?.challenges)
  const challengeCount = challenges
    ? Object.values(challenges).reduce((sum, list) => sum + list.length, 0)
    : (scoreboard?.challengeCount ?? 0)
  const challengeIdMap =
    challenges &&
    Object.keys(challenges).reduce((map, key) => {
      challenges[key].forEach((challenge) => map.set(challenge.id!, challenge))
      return map
    }, new Map<number, ChallengeInfo>())

  const valid = item && challenges && challengeIdMap

  // The original control unmounts in member view. Remember its key for focus on return.
  const [detail, setDetail] = useState<{ name: string | null; origin: string } | null>(null)
  const selectedUser = detail?.name ?? null
  const focusTarget = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    setDetail(null)
  }, [item?.id])

  useEffect(() => {
    if (detail) focusTarget.current?.focus()
  }, [detail])

  const userChallenges = useMemo(
    () => (item?.solvedChallenges ?? []).filter((c) => c.userName === selectedUser),
    [item?.solvedChallenges, selectedUser]
  )

  const userScore = useMemo(() => userChallenges.reduce((s, c) => s + (c.score ?? 0), 0), [userChallenges])

  const userFirstBloods = useMemo(
    () => userChallenges.filter((c) => c.type && BloodsTypes.includes(c.type)).length,
    [userChallenges]
  )

  // Virtual item for radar when a user is selected
  const radarItem = useMemo(
    () => (selectedUser ? { ...item!, solvedChallenges: userChallenges } : item),
    [selectedUser, item, userChallenges]
  )

  const radarData = useMemo(() => {
    if (!valid) return null
    return calculateScoreRadar(challenges, challengeIdMap, radarItem ?? undefined)
  }, [valid, challenges, challengeIdMap, radarItem])

  const memberContributionData = useMemo(() => {
    if (!valid) return null
    return calculateMemberContribution(item)
  }, [valid, item])

  // All distinct members who contributed a solve
  const members = useMemo(
    () => [...new Set((item?.solvedChallenges ?? []).map((c) => c.userName).filter((name): name is string => !!name))],
    [item?.solvedChallenges]
  )

  const visibleRows = selectedUser
    ? userChallenges.slice().sort((a, b) => dayjs(a.time).diff(dayjs(b.time)))
    : (item?.solvedChallenges ?? []).slice().sort((a, b) => dayjs(a.time).diff(dayjs(b.time)))

  return (
    <Modal
      {...modalProps}
      classNames={{ header: modalClasses.header, title: modalClasses.titleBar }}
      title={<ScoreboardTitle item={item} divisionMap={divisionMap} />}
    >
      <Stack align="center" gap="xs">
        <Stack w="100%" miw={0} gap="xs">
          {/* ── Charts ─────────────────────────────────────────────────── */}
          <Center h="14rem">
            {valid &&
              radarData &&
              (selectedUser ? (
                // User selected: show only radar for their category breakdown
                <TeamRadarMap {...radarData} />
              ) : (
                memberContributionData && (
                  <Group wrap="nowrap" gap={0} justify="center" w="100%" h="100%">
                    <TeamRadarMap {...radarData} />
                    <MemberContributionPie {...memberContributionData} />
                  </Group>
                )
              ))}
          </Center>

          {selectedUser && detail ? (
            <Group className={modalClasses.memberBar} gap="xs" wrap="nowrap">
              <Icon path={mdiAccountOutline} size={0.85} aria-hidden="true" />
              <Text size="sm" fw={650} className={modalClasses.memberName}>
                {selectedUser}
              </Text>
              <Button
                ref={focusTarget}
                type="button"
                variant="default"
                size="xs"
                leftSection={<Icon path={mdiArrowLeft} size={0.75} aria-hidden="true" />}
                onClick={() => setDetail({ ...detail, name: null })}
              >
                {t('common.button.back', 'Back to team view')}
              </Button>
            </Group>
          ) : (
            members.length > 1 && (
              <Group gap="xs" justify="center" wrap="wrap">
                {members.map((name) => (
                  <Button
                    key={name}
                    ref={detail?.origin === `member-${name}` ? focusTarget : undefined}
                    type="button"
                    variant="default"
                    size="xs"
                    className={modalClasses.memberButton}
                    leftSection={<Icon path={mdiAccountOutline} size={0.75} aria-hidden="true" />}
                    onClick={() => setDetail({ name, origin: `member-${name}` })}
                  >
                    {name}
                  </Button>
                ))}
              </Group>
            )
          )}

          <ScoreboardSummary
            item={item}
            challengeCount={challengeCount}
            member={
              selectedUser
                ? {
                    score: userScore,
                    solved: userChallenges.filter((c) => c.type !== SubmissionType.Partial).length,
                    bloods: userFirstBloods,
                  }
                : undefined
            }
          />
        </Stack>

        {(item?.solvedChallenges?.length ?? 0) > 0 ? (
          <TableViewport
            label={t('game.label.score_table.solve_history', 'Solved challenge history')}
            h="12rem"
            w="100%"
          >
            <Table
              className={tableClasses.table}
              aria-label={t('game.label.score_table.solve_history', 'Solved challenge history')}
            >
              <Table.Thead>
                <Table.Tr>
                  {!selectedUser && <Table.Th scope="col">{t('common.label.user')}</Table.Th>}
                  <Table.Th scope="col">{t('common.label.challenge')}</Table.Th>
                  <Table.Th scope="col">{t('game.label.score_table.type')}</Table.Th>
                  <Table.Th scope="col">{t('game.label.score_table.score')}</Table.Th>
                  <Table.Th scope="col">{t('common.label.time')}</Table.Th>
                </Table.Tr>
              </Table.Thead>
              <Table.Tbody>
                {challengeIdMap &&
                  visibleRows.map((chal, idx) => {
                    const info = challengeIdMap.get(chal.id!)
                    const isBlood = chal.type && BloodsTypes.includes(chal.type)
                    return (
                      <Table.Tr key={`${chal.id}-${idx}`}>
                        {!selectedUser && (
                          <Table.Td>
                            {chal.userName && (
                              <Button
                                ref={detail?.origin === `solve-${chal.id}` ? focusTarget : undefined}
                                type="button"
                                size="xs"
                                variant="subtle"
                                className={modalClasses.solverButton}
                                aria-label={t('game.label.score_table.open_user_detail', {
                                  defaultValue: 'Show contribution from {{user}}',
                                  user: chal.userName,
                                })}
                                onClick={() => setDetail({ name: chal.userName ?? null, origin: `solve-${chal.id}` })}
                              >
                                {chal.userName}
                              </Button>
                            )}
                          </Table.Td>
                        )}
                        <Table.Td>
                          <ScrollingText text={info?.title ?? `#${chal.id}`} miw="10rem" maw="16rem" />
                          {flagProgressText(chal.flagProgress) && (
                            <Text size="xs">{flagProgressText(chal.flagProgress)} flags</Text>
                          )}
                        </Table.Td>
                        <Table.Td fz="sm">{info?.category}</Table.Td>
                        <Table.Td ff="monospace" fz="sm">
                          <Group gap={4} wrap="nowrap">
                            {isBlood && (
                              <Icon path={mdiTrophyVariantOutline} size={0.6} color={theme.colors.orange[5]} />
                            )}
                            {chal.score}
                            {info && !info.disableBloodBonus && isBlood && (chal.score ?? 0) > info.score && (
                              <Text size="xs" c="dimmed" span>
                                {bloodBonusMap.get(chal.type!)?.descr}
                              </Text>
                            )}
                          </Group>
                        </Table.Td>
                        <Table.Td ff="monospace" fz="sm">
                          {dayjs(chal.time).locale(locale).format('SL HH:mm:ss')}
                        </Table.Td>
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
}
