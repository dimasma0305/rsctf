import {
  ActionIcon,
  Anchor,
  Badge,
  Card,
  Checkbox,
  Group,
  Loader,
  Progress,
  Switch,
  Text,
  ThemeIcon,
  Tooltip,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import {
  mdiAlertCircleOutline,
  mdiCheck,
  mdiCheckCircleOutline,
  mdiChessKing,
  mdiClockOutline,
  mdiCogOutline,
  mdiDatabaseEditOutline,
  mdiFileAlertOutline,
  mdiFlagOutline,
  mdiHammerWrench,
  mdiMinusCircleOutline,
  mdiPuzzleEditOutline,
  mdiSwordCross,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import { Dispatch, FC, SetStateAction, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { createOperationId, startControlJob, waitForControlJob } from '@Utils/ControlJobs'
import { useChallengeCategoryLabelMap, showErrorMsg } from '@Utils/Shared'
import api, { type ChallengeBuildStatus, ChallengeInfoModel, ChallengeCategory } from '@Api'
import classes from '@Styles/ChallengeEditCard.module.css'

interface BuildLabel {
  label: string
  hint?: string
  icon: string
  color: string
}

const buildLabels: Record<Exclude<ChallengeBuildStatus, 'None'>, BuildLabel> = {
  Queued: { label: 'queued', icon: mdiClockOutline, color: 'blue' },
  Building: { label: 'building', icon: mdiCogOutline, color: 'orange' },
  Success: { label: 'built', icon: mdiCheckCircleOutline, color: ACTION_COLORS.positive },
  NotApplicable: { label: 'not_applicable', hint: 'not_applicable_help', icon: mdiMinusCircleOutline, color: 'gray' },
  MissingDockerfile: {
    label: 'missing_dockerfile',
    hint: 'missing_dockerfile_help',
    icon: mdiFileAlertOutline,
    color: ACTION_COLORS.warning,
  },
  Failed: { label: 'build_failed', hint: 'build_failed_help', icon: mdiAlertCircleOutline, color: 'red' },
}

interface ChallengeEditCardProps {
  challenge: ChallengeInfoModel
  onToggle: (challenge: ChallengeInfoModel, setDisabled: Dispatch<SetStateAction<boolean>>) => void
  /**
   * Revalidate the parent challenge list. The card calls this after
   * triggering a Build so the badge + icon transition through
   * Queued → Building → Success/Failed without the operator having to
   * reload the page. The parent owns the single compact build-status poller;
   * cards never create timers of their own.
   */
  onMutate?: () => void
  /** When set, the card shows a selection checkbox (for batch actions). */
  selectable?: boolean
  selected?: boolean
  onSelectChange?: (checked: boolean) => void
}

export const ChallengeEditCard: FC<ChallengeEditCardProps> = ({
  challenge,
  onToggle,
  onMutate,
  selectable,
  selected,
  onSelectChange,
}) => {
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()
  // Fall back to Misc when the challenge's category isn't in the map (e.g. an
  // imported game carrying an unknown/legacy category): without this the
  // `data!.icon` below threw "Cannot read properties of undefined (reading 'icon')"
  // and crashed the whole admin challenges page.
  const data =
    challengeCategoryLabelMap.get(challenge.category as ChallengeCategory) ??
    challengeCategoryLabelMap.get(ChallengeCategory.Misc)
  const theme = useMantineTheme()
  const { id } = useParams()

  const [disabled, setDisabled] = useState(false)
  const [building, setBuilding] = useState(false)
  const buildFlight = useRef<Promise<void> | null>(null)
  const buildAbort = useRef(new AbortController())
  const { t } = useTranslation()
  const numId = parseInt(id ?? '-1')

  const inFlightBuild = challenge.buildStatus === 'Queued' || challenge.buildStatus === 'Building'

  // Only Container-type challenges can have a local Dockerfile to
  // build. Static/Dynamic Attachment challenges are file-only; showing
  // a Build button there is just noise. Same for challenges that
  // explicitly ship a registry image (NotApplicable).
  const isBuildable =
    (challenge.type === 'StaticContainer' ||
      challenge.type === 'DynamicContainer' ||
      challenge.type === 'AttackDefense' ||
      challenge.type === 'KingOfTheHill') &&
    challenge.buildStatus !== 'NotApplicable'

  useEffect(() => () => buildAbort.current.abort(), [])

  const onBuildNow = () => {
    if (challenge.id == null) return Promise.resolve()
    if (buildFlight.current) return buildFlight.current
    const operationId = createOperationId()
    const task = (async () => {
      setBuilding(true)
      try {
        const job = await startControlJob(
          operationId,
          () =>
            api.edit.editRebuildChallengeImage(numId, challenge.id!, operationId, {
              signal: buildAbort.current.signal,
            }),
          buildAbort.current.signal
        )
        showNotification({
          color: 'teal',
          message: t('admin.notification.builds.enqueued'),
          icon: <Icon path={mdiCheck} size={1} />,
        })
        await waitForControlJob(job, buildAbort.current.signal)
        onMutate?.()
      } catch (e) {
        if (!(e instanceof DOMException && e.name === 'AbortError')) showErrorMsg(e, t)
      } finally {
        setBuilding(false)
        buildFlight.current = null
      }
    })()
    buildFlight.current = task
    return task
  }

  const { colorScheme } = useMantineColorScheme()
  const build = challenge.buildStatus && challenge.buildStatus !== 'None' ? buildLabels[challenge.buildStatus] : null

  const color = data?.color ?? theme.primaryColor
  const colors = theme.colors[color]

  const minIdx = colorScheme === 'dark' ? 8 : 6
  const curIdx = colorScheme === 'dark' ? 6 : 4

  const [min, cur, totalScore] = [challenge.minScore ?? 0, challenge.score ?? 500, challenge.originalScore ?? 500]
  const tot = totalScore > 0 ? totalScore : 1
  const minRate = (min / tot) * 100
  const curRate = (cur / tot) * 100

  return (
    <Card
      component="article"
      withBorder
      padding="xs"
      radius="md"
      className={classes.card}
      data-selected={selected || undefined}
      aria-labelledby={`challenge-title-${challenge.id}`}
    >
      <Group gap={8} wrap="nowrap">
        {selectable && (
          <Checkbox
            size="md"
            checked={!!selected}
            onChange={(e) => onSelectChange?.(e.currentTarget.checked)}
            aria-label={t('admin.button.challenges.select_named', {
              defaultValue: 'Select challenge {{title}}',
              title: challenge.title,
            })}
          />
        )}
        <ThemeIcon size="sm" variant="light" color={color} className={classes.icon}>
          <Icon path={data?.icon ?? mdiFlagOutline} size={0.75} aria-hidden="true" />
        </ThemeIcon>
        <div className={classes.identity}>
          <Text component="h2" id={`challenge-title-${challenge.id}`} className={classes.title}>
            {challenge.title}
          </Text>
          <Text size="xs" c="dimmed">
            {data?.name ?? challenge.category}{' '}
            <Text span inherit ff="monospace">
              #{challenge.id}
            </Text>
          </Text>
        </div>
        <Switch
          color="var(--app-positive-fill)"
          disabled={disabled}
          checked={challenge.isEnabled}
          onChange={() => onToggle(challenge, setDisabled)}
          aria-label={t(
            challenge.isEnabled ? 'admin.button.challenges.disable_named' : 'admin.button.challenges.enable_named',
            {
              defaultValue: challenge.isEnabled ? 'Disable challenge {{title}}' : 'Enable challenge {{title}}',
              title: challenge.title,
            }
          )}
        />
      </Group>
      <div className={classes.details}>
        <Text size="xs" fw={650} ff="monospace">
          {challenge.score}
          <Text span inherit c="dimmed">
            /{challenge.originalScore} pts
          </Text>
        </Text>
        {challenge.type === 'AttackDefense' && (
          <Tooltip label={t('admin.content.review.badge.attack_defense_help')} multiline w={260}>
            <Badge variant="light" color="blue" leftSection={<Icon path={mdiSwordCross} size={0.65} />}>
              {t('admin.content.review.badge.attack_defense')}
            </Badge>
          </Tooltip>
        )}
        {challenge.type === 'KingOfTheHill' && (
          <Tooltip label={t('admin.content.review.badge.koth_help')} multiline w={260}>
            <Badge variant="light" color="violet" leftSection={<Icon path={mdiChessKing} size={0.65} />}>
              {t('admin.content.review.badge.koth')}
            </Badge>
          </Tooltip>
        )}
        {challenge.reviewStatus === 'Pending' && (
          <Badge variant="light" color="orange">{t('admin.content.review.badge.pending')}</Badge>
        )}
        {challenge.reviewStatus === 'Rejected' && (
          <Badge variant="light" color="red">{t('admin.content.review.badge.rejected')}</Badge>
        )}
        {build && (
          <Tooltip label={t(`admin.content.review.badge.${build.hint ?? build.label}`)} multiline w={240}>
            <Badge color={build.color} variant="light" leftSection={<Icon path={build.icon} size={0.65} />}>
              {t(`admin.content.review.badge.${build.label}`)}
            </Badge>
          </Tooltip>
        )}
        {challenge.type === 'AttackDefense' && (
          <Anchor component={Link} size="xs" to={`/admin/games/${id}/challenges/${challenge.id}#team-patching`}>
            {t('admin.ad.team_patching.title', 'Team patching')}
          </Anchor>
        )}
        <Group gap={0} wrap="nowrap" ml="auto">
          {isBuildable && (
            <Tooltip
              label={
                inFlightBuild ? t('admin.button.challenges.build_in_flight') : t('admin.button.challenges.build_now')
              }
              ta="end"
              position="left"
              offset={8}
              classNames={{ tooltip: classes.tooltip }}
            >
              <ActionIcon
                size="md"
                color={ACTION_COLORS.neutral}
                disabled={building || inFlightBuild}
                aria-label={
                  inFlightBuild ? t('admin.button.challenges.build_in_flight') : t('admin.button.challenges.build_now')
                }
                onClick={onBuildNow}
              >
                {building || inFlightBuild ? <Loader size="xs" /> : <Icon path={mdiHammerWrench} size={0.8} />}
              </ActionIcon>
            </Tooltip>
          )}
          <Tooltip
            label={t('admin.button.challenges.edit')}
            position="left"
            offset={8}
            classNames={{ tooltip: classes.tooltip }}
          >
            <ActionIcon
              size="md"
              color={ACTION_COLORS.neutral}
              component={Link}
              to={`/admin/games/${id}/challenges/${challenge.id}`}
              aria-label={t('admin.button.challenges.edit')}
            >
              <Icon path={mdiPuzzleEditOutline} size={0.8} />
            </ActionIcon>
          </Tooltip>
          <Tooltip
            label={t('admin.button.challenges.edit_more')}
            ta="end"
            position="left"
            offset={8}
            classNames={{ tooltip: classes.tooltip }}
          >
            <ActionIcon
              size="md"
              color={ACTION_COLORS.neutral}
              component={Link}
              to={`/admin/games/${id}/challenges/${challenge.id}/flags`}
              aria-label={t('admin.button.challenges.edit_more')}
            >
              <Icon path={mdiDatabaseEditOutline} size={0.8} />
            </ActionIcon>
          </Tooltip>
        </Group>
      </div>
      <Card.Section mt={4}>
        <Progress.Root radius={0} size="xs">
          <Progress.Section
            value={Math.max(0, minRate)}
            color={colors[minIdx]}
            aria-label={t('admin.content.games.challenges.minimum_score_progress', {
              defaultValue: '{{title}} minimum score',
              title: challenge.title,
            })}
          />
          <Progress.Section
            value={Math.max(0, curRate - minRate)}
            color={colors[curIdx]}
            aria-label={t('admin.content.games.challenges.current_score_progress', {
              defaultValue: '{{title}} current score above minimum',
              title: challenge.title,
            })}
          />
        </Progress.Root>
      </Card.Section>
    </Card>
  )
}
