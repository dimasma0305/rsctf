import {
  ActionIcon,
  Avatar,
  Badge,
  Button,
  CopyButton,
  Divider,
  Drawer,
  Group,
  Modal,
  ModalProps,
  ScrollArea,
  Stack,
  Text,
  Title,
  useMantineTheme,
  ScrollAreaAutosize,
  Input,
  Textarea,
  Tooltip,
  useComputedColorScheme,
} from '@mantine/core'
import { showNotification } from '@mantine/notifications'
import {
  mdiAlertCircleOutline,
  mdiArrowRight,
  mdiCheck,
  mdiClose,
  mdiCircleOutline,
  mdiContentCopy,
  mdiDownload,
  mdiFlag,
  mdiHexagonSlice2,
  mdiHexagonSlice4,
  mdiHexagonSlice6,
  mdiLightbulbOnOutline,
  mdiOpenInNew,
  mdiThumbUp,
  mdiThumbDown,
  mdiVpn,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import relativeTime from 'dayjs/plugin/relativeTime'
import {
  FC,
  MouseEvent as ReactMouseEvent,
  ReactNode,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from 'react'
import { useTranslation } from 'react-i18next'
import { AdChallengePanel } from '@Components/AdChallengePanel'
import type { AdStateOwner } from '@Components/AdChallengePanel'
import { ChallengeDeadlineNotice } from '@Components/ChallengeDeadlineNotice'
import { FlagInput } from '@Components/FlagInput'
import { FlagVerdictDialog } from '@Components/FlagVerdictOverlay'
import { InstanceEntry } from '@Components/InstanceEntry'
import { KothChallengePanel } from '@Components/KothChallengePanel'
import { ContentPlaceholder, InlineMarkdown, Markdown } from '@Components/MarkdownRenderer'
import { ReportProblem } from '@Components/ReportProblem'
import { ScrollingText } from '@Components/ScrollingText'
import { VpnAvailability } from '@Components/VpnAvailability'
import { ZipDirectory, ZipDirectoryContext, type DirectoryProps } from '@Components/competition/AdPatchActivity'
import type { PatchUnlockResult } from '@Components/competition/AdPatchPreviewPanel'
import { SourceHistoryOpenContext } from '@Components/competition/ByocSourceHistory'
import { AdScoringLabel } from '@Components/competition/CompetitionStatus'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { abbreviatedSha256, attachmentDownloadInfo, attachmentDownloadMode } from '@Utils/AttachmentDownload'
import { attachmentGrantErrorMessage, downloadGrantedAttachment } from '@Utils/AttachmentGrant'
import { challengeCloseBlock } from '@Utils/ChallengeCloseGate'
import { flagProgressText } from '@Utils/FlagProgress'
import { FlagVerdictKind, FlagVerdictState } from '@Utils/FlagVerdict'
import { useLanguage } from '@Utils/I18n'
import { getServerNowMilliseconds, useServerClockTimeout } from '@Utils/ServerClock'
import { ChallengeCategoryItemProps, HunamizeSize } from '@Utils/Shared'
import { ChallengeDetailModel, ChallengeType, ReviewRating, SolveReceiptMode, SubmissionType } from '@Api'
import classes from '@Styles/ChallengeModal.module.css'
import { AdPatchArchive } from './competition/AdPatchArchive'

dayjs.extend(relativeTime)

export interface SolverInfo {
  teamName: string
  teamAvatar: string | null
  userName: string | null
  type: SubmissionType
  time: number
}

export interface ChallengeModalProps extends Omit<ModalProps, 'children' | 'stackId' | 'title'> {
  onRevealInList?: () => void
  /** Same content/actions in the desktop competition workspace; mobile keeps the modal. */
  embedded?: boolean
  drawer?: boolean
  challenge?: ChallengeDetailModel
  loading?: boolean
  loadError?: string
  /** True when challenge material is withheld because the caller is outside
   * the event VPN. The modal presents setup before any internal target. */
  eventVpnDisconnected?: boolean
  eventVpnDownloading?: boolean
  onDownloadEventVpn?: () => void | Promise<void>
  /** The event requires VPN proof. Local attachment downloads then mint a
   * short-lived grant through the proof-aware client before navigating,
   * because a browser download cannot carry the proof header itself. */
  eventVpnRequired?: boolean
  /** A failed refresh after usable challenge material was already loaded. */
  refreshError?: string
  onRetryLoad?: () => void
  cateData: ChallengeCategoryItemProps
  solved?: boolean
  disabled?: boolean
  /** True while a flag submission is in-flight (network or server-side
   *  check) — renders a spinner inside the submit button. */
  submitting?: boolean
  /** Route the instance through the administrator test-container proxy while
   * keeping the player-facing lifecycle controls available in the preview. */
  testInstance?: boolean
  gameTitle?: string
  /** Optional event route shown only when the modal was opened from a global
   * challenge catalog rather than from inside the event. */
  eventHref?: string
  gameEnded?: boolean
  practiceMode?: boolean
  flag: string
  setFlag: (value: string | React.ChangeEvent<any> | null | undefined) => void
  receiptProof: string
  setReceiptProof: (value: string | React.ChangeEvent<any> | null | undefined) => void
  onCreate: () => void
  onExtend?: () => void | Promise<void>
  onDestroy: () => void
  onSubmitFlag: () => void
  onDownload?: () => void
  onReviewSubmit?: (rating: ReviewRating, comment: string) => Promise<void>
  /** True only when the flag was accepted in this browser session (not a pre-existing solve). */
  justSolved?: boolean
  solvers?: SolverInfo[]
  solverTotal?: number
  solverError?: string
  /** When set, the modal is rendering an A&D challenge — switches the footer
   *  from the flag-submit form to the AdChallengePanel (status + API docs). */
  gameId?: number
  flagVerdict?: FlagVerdictState | null
  onDismissFlagVerdict?: () => void
  adStateOwner?: AdStateOwner
  /** Caller-owned content rendered below the review block once solved. It
   * never takes focus by itself; only `closeRequirement` can gate closing. */
  solvedExtras?: ReactNode
  /** Caller-owned requirement that also blocks closing while set (for example
   * a required disclosure). `focus` moves focus to where it can be completed. */
  closeRequirement?: ChallengeCloseRequirement | null
}

export interface ChallengeCloseRequirement {
  /** Short noun phrase naming what is left, e.g. "AI chat disclosure". */
  label: string
  focus: () => void
}

export const ChallengeModal: FC<ChallengeModalProps> = (props) => {
  const {
    challenge,
    embedded = false,
    drawer = false,
    loading,
    loadError,
    eventVpnDisconnected,
    eventVpnDownloading,
    onDownloadEventVpn,
    eventVpnRequired,
    refreshError,
    onRetryLoad,
    cateData,
    solved,
    justSolved,
    disabled,
    submitting,
    testInstance,
    gameTitle,
    eventHref,
    gameEnded,
    practiceMode,
    flag,
    setFlag,
    receiptProof,
    setReceiptProof,
    onCreate,
    onExtend,
    onDestroy,
    onDownload,
    onSubmitFlag,
    onReviewSubmit,
    solvers,
    solverTotal,
    solverError,
    gameId,
    flagVerdict: submissionVerdict,
    onDismissFlagVerdict,
    adStateOwner,
    solvedExtras,
    closeRequirement,
    withOverlay = true,
    overlayProps,
    withCloseButton = true,
    closeButtonProps,
    onRevealInList,
    ...modalProps
  } = props
  // A&D and KotH both run on the live engine — neither has a static challenge
  // score worth showing. Without including KotH, the modal would print the
  // default OriginalScore (e.g. "100 pts") in the header — meaningless for a hill.
  const isKoth = challenge?.type === ChallengeType.KingOfTheHill
  const isAd = challenge?.type === ChallengeType.AttackDefense || isKoth
  // Once an A&D/KotH game has ENDED in practice mode, its challenges fall back to
  // the standard per-team practice container (its own connection address) instead
  // of the live defending-service / hill panel — the backend gates this the same
  // way (GameChallenge.AllowsPracticeContainer) and serves the container context.
  const isPracticeContainer = isAd && !!gameEnded && !!practiceMode
  const readOnlyArchive = !!gameEnded && !practiceMode
  const { t } = useTranslation()
  const theme = useMantineTheme()
  const colorScheme = useComputedColorScheme('dark')
  const reviewOutlineShade = colorScheme === 'dark' ? 4 : 9
  const { locale } = useLanguage()

  const [rating, setRating] = useState<ReviewRating>(ReviewRating.None)
  const [comment, setComment] = useState('')
  const [isSubmittingReview, setIsSubmittingReview] = useState(false)
  const [reviewSubmitted, setReviewSubmitted] = useState(false)
  const reviewSubmittingRef = useRef(false)
  const reviewChallengeIdRef = useRef<number | undefined>((challenge as any)?.id)
  const flagInputRef = useRef<HTMLInputElement>(null)
  const reviewStartRef = useRef<HTMLButtonElement>(null)
  const reviewCommentRef = useRef<HTMLTextAreaElement>(null)
  const closeButtonRef = useRef<HTMLButtonElement>(null)
  const inlinePanelRef = useRef<HTMLElement>(null)
  const panelHeadingRef = useRef<HTMLHeadingElement>(null)
  const [patchResult, setPatchResult] = useState<
    (PatchUnlockResult & FlagVerdictState & { challengeId?: number }) | null
  >(null)
  const patchSequence = useRef(0)
  const patchVerdict = patchResult?.challengeId === challenge?.id && modalProps.opened ? patchResult : null
  const flagVerdict = patchVerdict ?? submissionVerdict
  const [reportFor, setReportFor] = useState<number>()
  const reportButton = useRef<HTMLButtonElement>(null)
  const reportOpen = reportFor !== undefined && reportFor === challenge?.id && !!modalProps.opened
  const [historyOpen, setHistoryOpen] = useState(false)
  const [directory, setDirectory] = useState<DirectoryProps>()
  const directoryButton = useRef<HTMLButtonElement>(null)
  const restoreChildFocus = useRef<'directory' | 'report' | null>(null)
  const directoryControl = useMemo(() => ({
    trigger: directoryButton,
    open: (next: DirectoryProps) => {
      restoreChildFocus.current = 'directory'
      setDirectory(next)
    },
    withdraw: (serviceId: number) => setDirectory(current => current?.serviceId === serviceId ? undefined : current),
  }), [])
  const directoryOpen =
    !!directory &&
    modalProps.opened &&
    directory.gameId === gameId &&
    directory.challengeId === challenge?.id &&
    adStateOwner?.data?.services.some(
      (service) => service.adTeamServiceId === directory.serviceId && service.challengeId === challenge?.id
        && !service.selfHosted && service.zipPatchEnabled !== false
    )
  useEffect(() => {
    if (directory && !directoryOpen) {
      if (!modalProps.opened || directory.gameId !== gameId || directory.challengeId !== challenge?.id) {
        restoreChildFocus.current = null
      }
      setDirectory(undefined)
    }
    if (directory || reportOpen || !restoreChildFocus.current) return
    // Wait until React has removed inert from the current presentation.
    const opener = restoreChildFocus.current === 'report' ? reportButton : directoryButton
    restoreChildFocus.current = null
    const target = opener.current ?? panelHeadingRef.current ?? closeButtonRef.current
    target?.focus()
  }, [directory, directoryOpen, reportOpen, modalProps.opened, gameId, challenge?.id])
  const childDialogOpen = !!flagVerdict || reportOpen || historyOpen || !!directoryOpen
  const [focusAfterVerdict, setFocusAfterVerdict] = useState<FlagVerdictKind | PatchUnlockResult | null>(null)
  // This component is also mounted already-open from a challenge card. Give
  // Mantine's portal a closed first frame so its entrance can run in that case.
  // Only presentation waits; the caller's data/request ownership is unchanged.
  const [presentationMounted, setPresentationMounted] = useState(false)
  useEffect(() => {
    const frame = window.requestAnimationFrame(() => setPresentationMounted(true))
    return () => window.cancelAnimationFrame(frame)
  }, [])
  useEffect(() => {
    setPatchResult(null)
    setFocusAfterVerdict(null)
  }, [challenge?.id, modalProps.opened])
  useEffect(() => {
    const heading = panelHeadingRef.current
    if (!embedded || !modalProps.opened || !heading || heading.closest('[inert]')) return
    if (inlinePanelRef.current) inlinePanelRef.current.scrollTop = 0
    // The detail response can arrive after the player has returned to the toolbar.
    if (document.activeElement?.closest('[data-challenge-toolbar], [role="dialog"]')) return
    heading.focus({ preventScroll: true })
  }, [embedded, modalProps.opened, challenge?.id])

  const showPatchUnlockResult = (result: PatchUnlockResult) => {
    setPatchResult({
      ...result,
      context: 'patch-unlock',
      sequence: ++patchSequence.current,
      challengeId: challenge?.id,
    })
  }

  const dismissFlagVerdict = () => {
    if (patchVerdict) {
      setFocusAfterVerdict(patchVerdict)
      setPatchResult(null)
      return
    }
    if (!flagVerdict || !onDismissFlagVerdict) return
    setFocusAfterVerdict(flagVerdict.kind)
    onDismissFlagVerdict()
  }

  useEffect(() => {
    reviewChallengeIdRef.current = (challenge as any)?.id
    if (flagVerdict || !focusAfterVerdict) return

    // The underlying dialog reactivates its focus trap after the result closes.
    // Its autofocus target and explicit focus restoration must agree.
    const frame = window.requestAnimationFrame(() => {
      const preferredTarget =
        typeof focusAfterVerdict === 'object'
          ? focusAfterVerdict.focusTarget()
          : focusAfterVerdict === 'success'
            ? reviewStartRef.current
            : flagInputRef.current
      const target =
        preferredTarget && !preferredTarget.disabled
          ? preferredTarget
          : (closeButtonRef.current ?? panelHeadingRef.current)
      target?.focus({ preventScroll: true })
    })

    return () => window.cancelAnimationFrame(frame)
  }, [flagVerdict, focusAfterVerdict])

  // Reset review state only when a fresh in-session solve occurs
  useEffect(() => {
    if (justSolved) setReviewSubmitted(false)
  }, [justSolved])

  // On switching to a different challenge, sync the review controls to it: prefill
  // the user's existing rating/comment and clear the "submitted this session" flag.
  // Keyed on the challenge id — otherwise submitting one review leaves
  // reviewSubmitted=true and blocks the review UI on every OTHER challenge.
  useEffect(() => {
    reviewSubmittingRef.current = false
    setIsSubmittingReview(false)
    setRating((challenge as any)?.userRating ?? ReviewRating.None)
    setComment((challenge as any)?.userComment ?? '')
    setReviewSubmitted(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [(challenge as any)?.id])

  // The review submit resolves asynchronously; read the caller's latest gate then.
  const closeRequirementRef = useRef(closeRequirement)
  closeRequirementRef.current = closeRequirement

  // Block close for a fresh in-session solve that hasn't been reviewed yet, and
  // while the caller reports an unmet requirement. One message names what is
  // left; focus goes to the review first, then to the caller's requirement.
  const handleClose = () => {
    const requirement = closeRequirementRef.current
    const block = challengeCloseBlock(Boolean(justSolved && !reviewSubmitted), Boolean(requirement))
    if (block) {
      showNotification({
        color: 'orange',
        message:
          block === 'review'
            ? t('challenge.review.required_to_close', 'Please rate this challenge before closing')
            : block === 'both'
              ? t(
                  'challenge.close_blocked.both',
                  'Rate this challenge and complete the {{requirement}} before closing',
                  {
                    requirement: requirement?.label,
                  }
                )
              : t('challenge.close_blocked.requirement', 'Complete the {{requirement}} before closing', {
                  requirement: requirement?.label,
                }),
        icon: <Icon path={mdiAlertCircleOutline} size={1} />,
        autoClose: 3000,
      })
      if (block === 'requirement') requirement?.focus()
      else reviewStartRef.current?.focus()
      return
    }
    setFlag('')
    modalProps.onClose()
  }

  const deadlineTime = useMemo(() => (challenge?.deadline ? dayjs(challenge.deadline) : null), [challenge?.deadline])
  // ChallengePanel retains this component after close. Keep the full modal off
  // the one-second ticker and wake it only at an active deadline boundary.
  const [, setDeadlineRevision] = useState(0)
  const requestDeadlineCheck = useCallback(() => setDeadlineRevision((revision) => revision + 1), [])
  useServerClockTimeout(requestDeadlineCheck, modalProps.opened && deadlineTime ? deadlineTime.valueOf() : null)
  const isDeadlinePassed = deadlineTime ? dayjs(getServerNowMilliseconds()).isAfter(deadlineTime) : false

  const isLimitReached = (challenge?.limit && (challenge.attempts ?? 0) >= challenge.limit) || false

  const isContainer =
    challenge?.type === ChallengeType.StaticContainer ||
    challenge?.type === ChallengeType.DynamicContainer ||
    isPracticeContainer

  const competitionTitle = (
    <span className={classes.competitionTitle}>
      <span className={classes.competitionMeta}>
        {cateData && <Icon path={cateData.icon} size={0.85} aria-hidden="true" />}
        <span>
          {cateData?.name ?? challenge?.category} · {isKoth ? 'KoTH' : 'A&D'}
        </span>
        <span className={classes.scoringLabel}>
          {readOnlyArchive ? (
            t('challenge.content.archived', 'ARCHIVED')
          ) : isPracticeContainer ? (
            t('game.arena.practice', 'Practice')
          ) : !isKoth && adStateOwner ? (
            <AdScoringLabel state={adStateOwner.data} error={adStateOwner.error} />
          ) : (
            t('common.workspace.live_scoring', 'Live scoring')
          )}
        </span>
      </span>
      <span>{challenge?.title}</span>
    </span>
  )

  const title = isAd ? (
    competitionTitle
  ) : (
    <Stack gap="xs">
      <Group w="100%" justify="space-between" gap="xs">
        <Group wrap="nowrap" gap="sm" flex="1 1 10rem" miw={0}>
          {cateData && (
            <Icon path={cateData.icon} size={1.2} color={theme.colors[cateData.color][5]} className={classes.titleIcon} />
          )}
          <Title order={2} size="h4" lineClamp={3} className={classes.titleText} title={challenge?.title ?? ''}>
            {challenge?.title ?? ''}
          </Title>
        </Group>
        {readOnlyArchive ? (
          <Text className={classes.titleScore} fw="bold" c="dimmed" ff="monospace" ta="right">
            {t('challenge.content.archived', 'ARCHIVED')}
          </Text>
        ) : (
          <Text className={classes.titleScore} fw="bold" ff="monospace" ta="right">
            {challenge?.score ?? 0} pts
          </Text>
        )}
      </Group>
      <Divider size="md" color={cateData?.color} />
      {flagProgressText(challenge?.flagProgress) && (
        <Text size="sm" role="status">
          {t(
            'challenge.flags.progress',
            '{{progress}} flags completed. Each distinct flag earns a share of the current challenge value.',
            { progress: flagProgressText(challenge?.flagProgress) }
          )}
        </Text>
      )}
    </Stack>
  )

  const solverIconMap = new Map([
    [SubmissionType.FirstBlood, { path: mdiHexagonSlice6, color: theme.colors.yellow[5] }],
    [SubmissionType.SecondBlood, { path: mdiHexagonSlice4, color: theme.colors.gray[4] }],
    [SubmissionType.ThirdBlood, { path: mdiHexagonSlice2, color: theme.colors.orange[6] }],
    [SubmissionType.Normal, { path: mdiFlag, color: theme.colors[theme.primaryColor][5] }],
  ])

  const content = (
    <ScrollAreaAutosize
      mah={embedded || drawer ? undefined : '52vh'}
      maw="100%"
      scrollbars="y"
      scrollbarSize={6}
      type="scroll"
      data-guide="challenge-material"
    >
      {onRevealInList && (
        <StatusAlert
          tone="neutral"
          mb="xs"
          p="xs"
          action={
            <Button
              size="xs"
              variant="default"
              onClick={() => {
                onRevealInList()
                const target = panelHeadingRef.current ?? closeButtonRef.current
                target?.focus()
              }}
            >
              {t('challenge.reveal_in_list', 'Clear filters to show in list')}
            </Button>
          }
        >
          {t('challenge.filtered_out', 'Your filters hide this challenge from the list.')}
        </StatusAlert>
      )}
      {loadError ? (
        <StatusAlert
          tone={eventVpnDisconnected ? 'info' : 'error'}
          iconPath={eventVpnDisconnected ? mdiVpn : undefined}
          title={
            eventVpnDisconnected
              ? t('challenge.vpn.required.title', 'Connect to the event VPN first')
              : t('challenge.content.load_failed.title', 'Challenge could not be loaded')
          }
          role="alert"
        >
          <Stack gap="sm">
            <Text size="sm">{loadError}</Text>
            {eventVpnDisconnected && (
              <VpnAvailability>
                <Text size="sm">
                  {t(
                    'challenge.vpn.required.instructions',
                    'Download and import your personal WireGuard profile, connect it, then retry. Challenge targets stay hidden until the VPN connection is verified.'
                  )}
                </Text>
                {onDownloadEventVpn && (
                  <Button
                    onClick={() => void onDownloadEventVpn()}
                    loading={eventVpnDownloading}
                    leftSection={<Icon path={mdiVpn} size={0.8} aria-hidden="true" />}
                    data-guide="event-vpn-download"
                  >
                    {t('game.button.event_vpn', 'Download event VPN')}
                  </Button>
                )}
              </VpnAvailability>
            )}
            <Group gap="sm" wrap="wrap">
              {onRetryLoad && (
                <Button variant="default" onClick={onRetryLoad}>
                  {eventVpnDisconnected
                    ? t('challenge.vpn.retry', 'I’m connected — retry')
                    : t('common.button.retry', 'Retry')}
                </Button>
              )}
            </Group>
          </Stack>
        </StatusAlert>
      ) : loading || challenge?.content === undefined ? (
        <ContentPlaceholder />
      ) : (
        <>
          {readOnlyArchive && (
            <StatusAlert mb="md" tone="info" variant="light">
              {t(
                'challenge.content.read_only_archive',
                'This event has ended. Challenge material is read-only; submissions and workloads are closed.'
              )}
            </StatusAlert>
          )}
          {refreshError && (
            <StatusAlert mb="md" tone="warning" variant="light" role="status">
              <Stack gap="xs">
                <Text size="sm">{refreshError}</Text>
                {onRetryLoad && (
                  <Button size="xs" variant="default" onClick={onRetryLoad}>
                    {t('common.button.retry', 'Retry')}
                  </Button>
                )}
              </Stack>
            </StatusAlert>
          )}
          <Markdown key={challenge.id ?? 'challenge-material'} source={challenge.content ?? ''} />
          {challenge.hints && challenge.hints.length > 0 && (
            <Stack gap={2} pt="sm">
              {challenge.hints.map((hint) => (
                <Group key={hint} gap="xs" align="flex-start" wrap="nowrap">
                  <Icon path={mdiLightbulbOnOutline} size={0.8} color={theme.colors.yellow[5]} />
                  <InlineMarkdown key={hint} size="sm" maw="calc(100% - 2rem)" source={hint} />
                </Group>
              ))}
            </Stack>
          )}

          {gameId && challenge.id && !testInstance && !readOnlyArchive && modalProps.opened && (
            <Group p={isAd ? 0 : 'xs'} justify="flex-end">
              <Button
                ref={reportButton}
                variant="subtle"
                size="xs"
                aria-haspopup="dialog"
                aria-expanded={reportOpen}
                leftSection={<Icon path={mdiAlertCircleOutline} size={0.75} aria-hidden />}
                onClick={() => setReportFor(challenge.id)}
              >
                {t('challenge.report.title', 'Report challenge')}
              </Button>
            </Group>
          )}
          {solvers && solvers.length > 0 && (
            <Stack gap={4} pt="md">
              <Divider
                label={
                  <Text size="xs" c="dimmed" fw={500}>
                    Solved by {solverTotal ?? solvers.length} {(solverTotal ?? solvers.length) === 1 ? 'team' : 'teams'}
                  </Text>
                }
                labelPosition="left"
              />
              <ScrollArea h={Math.min(solvers.length * 30, 165)} scrollbarSize={4}>
                <Stack gap={1}>
                  {solvers.map((s, i) => {
                    const icon = solverIconMap.get(s.type) ?? solverIconMap.get(SubmissionType.Normal)!
                    return (
                      <Group key={i} gap={6} wrap="nowrap" px={2} style={{ minWidth: 0 }}>
                        {/* Solve position */}
                        <Text size="xs" c="dimmed" ff="monospace" w={22} ta="right" style={{ flexShrink: 0 }}>
                          {i + 1}.
                        </Text>

                        {/* Blood / solve-type icon */}
                        <Icon path={icon.path} size={0.7} color={icon.color} style={{ flexShrink: 0 }} />

                        {/* Team avatar */}
                        <Avatar src={s.teamAvatar} size={18} radius="xl" style={{ flexShrink: 0 }}>
                          {s.teamName.slice(0, 1)}
                        </Avatar>

                        {/* Team name */}
                        <ScrollingText text={s.teamName} size="xs" fw={600} style={{ flex: '2 1 0', minWidth: 0 }} />

                        {/* Username */}
                        {s.userName && (
                          <ScrollingText
                            text={s.userName}
                            size="xs"
                            c="dimmed"
                            style={{ flex: '1.5 1 0', minWidth: 0 }}
                          />
                        )}

                        {/* Relative time */}
                        <Text size="xs" c="dimmed" ff="monospace" ml="auto" style={{ flexShrink: 0 }}>
                          {dayjs(s.time).fromNow()}
                        </Text>
                      </Group>
                    )
                  })}
                </Stack>
              </ScrollArea>
              {typeof solverTotal === 'number' && solverTotal > solvers.length && (
                <Text size="xs" c="dimmed">
                  {t('challenge.content.earliest_solvers', 'Showing the earliest {{count}} solves.', {
                    count: solvers.length,
                  })}
                </Text>
              )}
            </Stack>
          )}
          {solverError && (
            <StatusAlert mt="md" tone="warning" variant="light">
              <Stack gap="xs">
                <Text size="sm">{solverError}</Text>
                {onRetryLoad && (
                  <Button size="xs" variant="subtle" onClick={onRetryLoad}>
                    {t('common.button.retry', 'Retry')}
                  </Button>
                )}
              </Stack>
            </StatusAlert>
          )}
        </>
      )}
    </ScrollAreaAutosize>
  )

  const withDeadline = deadlineTime && !isDeadlinePassed
  const deadline = modalProps.opened && withDeadline && (
    <ChallengeDeadlineNotice deadline={deadlineTime} locale={locale} onExpiredChange={requestDeadlineCheck} />
  )

  const withAttachment = !!challenge?.context?.url || onDownload

  const link = challenge?.context?.url
  const downloadInfo = attachmentDownloadInfo(link, challenge?.context?.sha256)
  const local = downloadInfo.isLocal
  const attachmentSize = challenge?.context?.fileSize
  const downloadMode = attachmentDownloadMode(downloadInfo, {
    hasCustomDownload: Boolean(onDownload),
    eventVpnRequired,
    gameId,
  })
  const [attachmentGranting, setAttachmentGranting] = useState(false)
  const [attachmentError, setAttachmentError] = useState<string>()
  const attachmentErrorId = useId()
  useEffect(() => {
    setAttachmentError(undefined)
  }, [challenge?.id, link])

  const onGrantedDownload = async () => {
    if (attachmentGranting || !link || !gameId || !downloadInfo.sha256) return
    setAttachmentGranting(true)
    setAttachmentError(undefined)
    try {
      await downloadGrantedAttachment(gameId, downloadInfo.sha256, link, downloadInfo.filename)
    } catch (error) {
      setAttachmentError(attachmentGrantErrorMessage(error, t))
    } finally {
      setAttachmentGranting(false)
    }
  }

  const onAttachmentClick =
    downloadMode === 'custom'
      ? (e: ReactMouseEvent<HTMLAnchorElement>) => {
          e.preventDefault()
          onDownload?.()
        }
      : downloadMode === 'granted'
        ? (e: ReactMouseEvent<HTMLAnchorElement>) => {
            e.preventDefault()
            void onGrantedDownload()
          }
        : undefined

  const attachment = withAttachment && (
    <Stack className={classes.attachment} gap={6} data-guide="challenge-attachment">
      <Group gap="sm" justify="space-between" align="flex-start" wrap="wrap">
        <Stack gap={1} className={classes.attachmentName}>
          <Text fw={700} size="sm">
            {t('challenge.button.download.attachment')}
          </Text>
          {downloadInfo.filename && (
            <Text size="xs" c="dimmed" title={downloadInfo.filename} truncate>
              {downloadInfo.filename}
            </Text>
          )}
        </Stack>
        <Button
          component="a"
          href={link ?? '#'}
          data-guide="challenge-attachment-download"
          data-download-mode={downloadMode}
          variant="default"
          size="xs"
          target={downloadMode === 'external' ? '_blank' : undefined}
          rel={downloadMode === 'external' ? 'noreferrer' : undefined}
          download={local ? (downloadInfo.filename ?? true) : undefined}
          leftSection={<Icon path={local ? mdiDownload : mdiOpenInNew} size={0.8} />}
          loading={attachmentGranting}
          aria-busy={attachmentGranting || undefined}
          aria-describedby={attachmentError ? attachmentErrorId : undefined}
          onClick={onAttachmentClick}
        >
          {local ? t('challenge.button.download.now', 'Download now') : t('common.content.external_link')}
        </Button>
      </Group>

      {attachmentError && (
        <StatusAlert
          id={attachmentErrorId}
          tone="info"
          variant="light"
          iconPath={mdiVpn}
          role="alert"
          data-guide="challenge-attachment-error"
        >
          <Text size="sm">{attachmentError}</Text>
        </StatusAlert>
      )}

      {local && (
        <Group gap={6} align="center" wrap="wrap">
          {typeof attachmentSize === 'number' && attachmentSize >= 0 && (
            <Badge variant="light" color="gray" size="sm">
              {HunamizeSize(attachmentSize)}
            </Badge>
          )}
          <Badge variant="light" color="green" size="sm">
            {t('challenge.content.attachment.resumable', 'Resumable')}
          </Badge>
          {downloadInfo.sha256 && (
            <Group gap={3} wrap="nowrap" style={{ minWidth: 0 }}>
              <Text size="xs" c="dimmed">
                SHA-256
              </Text>
              <Text size="xs" ff="monospace" c="dimmed">
                {abbreviatedSha256(downloadInfo.sha256)}
              </Text>
              <CopyButton value={downloadInfo.sha256} timeout={1500}>
                {({ copied, copy }) => (
                  <Tooltip label={copied ? t('common.content.copied', 'Copied') : t('common.button.copy')}>
                    <ActionIcon
                      size="md"
                      color={copied ? ACTION_COLORS.positive : ACTION_COLORS.neutral}
                      onClick={copy}
                      aria-label={copied ? t('common.content.copied', 'Copied') : t('common.button.copy')}
                    >
                      <Icon path={copied ? mdiCheck : mdiContentCopy} size={0.7} />
                    </ActionIcon>
                  </Tooltip>
                )}
              </CopyButton>
            </Group>
          )}
        </Group>
      )}
    </Stack>
  )

  const withInstance = !readOnlyArchive && isContainer && challenge?.context

  const instance = withInstance && (
    <InstanceEntry
      test={testInstance}
      lifecycleControls={testInstance}
      label={`${challenge.title} @ ${gameTitle}`}
      context={challenge.context!}
      onCreate={onCreate}
      onExtend={onExtend}
      onDestroy={onDestroy}
      disabled={disabled}
    />
  )

  const attemptsInfo = useMemo(() => {
    if (typeof challenge?.attempts !== 'number' || solved) return null

    let content = null
    if (deadlineTime && isDeadlinePassed) {
      content = t('challenge.content.deadline.expired', {
        deadline: deadlineTime.locale(locale).format('L LTS'),
      })
    } else if (challenge?.limit) {
      const remaining = challenge.limit - challenge.attempts
      if (remaining > 0) {
        content = t('challenge.content.attempts.remaining', { remaining })
      } else {
        content = t('challenge.content.attempts.exhausted')
      }
    } else if (challenge.attempts > 0) {
      content = t('challenge.content.attempts.count', { count: challenge.attempts })
    } else {
      return null
    }

    return <Input.Label>{content}</Input.Label>
  }, [challenge?.attempts, challenge?.limit, solved, deadlineTime, locale, isDeadlinePassed, t])

  const inputValue = solved
    ? t('challenge.content.already_solved')
    : isLimitReached
      ? t('challenge.content.attempts.placeholder')
      : flag

  // Allow submission if deadline not passed OR (game ended AND practice mode enabled)
  const canSubmitDespiteDeadline = !isDeadlinePassed || (gameEnded && practiceMode)
  const inputDisabled =
    disabled || loading || Boolean(loadError) || solved || isLimitReached || !canSubmitDespiteDeadline

  // Any SOLVED challenge can be rated/edited (matches the backend upsert), not only
  // one solved in this browser session, and the controls stay visible after
  // submitting so the rating/comment remains editable. The "please rate before
  // closing" nudge stays fresh-solve only.
  const hasExistingReview =
    (challenge as any)?.userRating != null && (challenge as any)?.userRating !== ReviewRating.None
  const reviewSection = solved && (
    <Stack gap="sm">
      <Divider label={t('challenge.review.label', 'Rate this challenge')} labelPosition="center" />
      {justSolved && (
        <StatusAlert tone="warning" p="xs">
          <Text size="xs">
            {t('challenge.review.required_notice', 'Please rate this challenge — you can close after submitting.')}
          </Text>
        </StatusAlert>
      )}
      <Group grow>
        <Button
          ref={reviewStartRef}
          data-autofocus={focusAfterVerdict === 'success' || undefined}
          variant={rating === ReviewRating.Like ? 'filled' : 'default'}
          color="teal"
          radius="md"
          leftSection={<Icon path={mdiThumbUp} size="1.2rem" />}
          onClick={() => setRating(ReviewRating.Like)}
          styles={(theme) => ({
            root: {
              borderColor: rating === ReviewRating.Like ? undefined : theme.colors.teal[reviewOutlineShade],
              color: rating === ReviewRating.Like ? undefined : theme.colors.teal[reviewOutlineShade],
              borderWidth: rating === ReviewRating.Like ? undefined : '1px',
            },
          })}
        >
          {t('common.label.like', 'Recommended')}
        </Button>
        <Button
          variant={rating === ReviewRating.Dislike ? 'filled' : 'default'}
          color="red"
          radius="md"
          leftSection={<Icon path={mdiThumbDown} size="1.2rem" />}
          onClick={() => setRating(ReviewRating.Dislike)}
          styles={(theme) => ({
            root: {
              borderColor: rating === ReviewRating.Dislike ? undefined : theme.colors.red[reviewOutlineShade],
              color: rating === ReviewRating.Dislike ? undefined : theme.colors.red[reviewOutlineShade],
              borderWidth: rating === ReviewRating.Dislike ? undefined : '1px',
            },
          })}
        >
          {t('common.label.dislike', 'Not Recommended')}
        </Button>
      </Group>

      <Stack gap={4}>
        <Textarea
          ref={reviewCommentRef}
          label={t('challenge.review.comment', 'Comment')}
          placeholder={t('challenge.review.placeholder', 'Leave a comment...')}
          value={comment}
          autosize
          minRows={3}
          maxRows={6}
          maxLength={1000}
          onChange={(e) => setComment(e.currentTarget.value)}
        />
        <Group justify="space-between">
          <Text size="xs" c="dimmed">
            {/* Spacer or additional info if needed */}
          </Text>
          <Text size="xs" c={comment.length >= 1000 ? 'red' : 'dimmed'}>
            {comment.length} / 1000
          </Text>
        </Group>
      </Stack>

      <Group justify="flex-end">
        <Button
          loading={isSubmittingReview}
          disabled={rating === ReviewRating.None}
          onClick={async () => {
            if (!onReviewSubmit || reviewSubmittingRef.current) return
            const reviewChallengeId = (challenge as any)?.id as number | undefined
            reviewSubmittingRef.current = true
            setIsSubmittingReview(true)
            try {
              await onReviewSubmit(rating, comment)
              if (reviewChallengeIdRef.current !== reviewChallengeId) return
              setReviewSubmitted(true)
              // Fresh-solve nudge: submit then close. When editing an existing
              // review, keep the modal open so it stays editable. A pending
              // caller requirement keeps it open and receives focus instead.
              const requirement = closeRequirementRef.current
              if (justSolved && requirement) {
                window.requestAnimationFrame(() => requirement.focus())
              } else if (justSolved) {
                setFlag('')
                modalProps.onClose()
              }
            } catch {
              window.requestAnimationFrame(() => reviewCommentRef.current?.focus({ preventScroll: true }))
            } finally {
              if (reviewChallengeIdRef.current === reviewChallengeId) {
                reviewSubmittingRef.current = false
                setIsSubmittingReview(false)
              }
            }
          }}
        >
          {justSolved
            ? closeRequirement
              ? t('challenge.review.submit_and_continue', 'Submit & continue')
              : t('challenge.review.submit_and_close', 'Submit & Close')
            : hasExistingReview
              ? t('challenge.review.update', 'Update review')
              : t('challenge.review.save', 'Save review')}
        </Button>
      </Group>
    </Stack>
  )

  const eventAction = eventHref && (
    <>
      <Divider />
      <Group justify="space-between" gap="sm" wrap="wrap">
        <Text size="sm" c="dimmed" fw={600} lineClamp={1} style={{ flex: '1 1 12rem' }}>
          {gameTitle}
        </Text>
        <Button
          component="a"
          href={eventHref}
          variant="default"
          size="xs"
          rightSection={<Icon path={mdiArrowRight} size={0.75} />}
        >
          {t('challenge.button.go_to_event', 'Go to event')}
        </Button>
      </Group>
    </>
  )

  const footer =
    loading || loadError ? null : isAd && gameId && !isPracticeContainer && !readOnlyArchive ? (
      <Stack gap="sm" className={`${classes.footer} ${classes.competitionFooter}`}>
        {/* A&D/KotH challenges can ship a downloadable attachment (e.g. the
          service source to attack + patch) just like jeopardy challenges. */}
        {withAttachment && attachment}
        {/* KotH has a shared hill, no per-team service — AdChallengePanel's
          adState.services.find would return undefined and render the
          misleading "no service for your team yet" alert. Route to the
          KotH-specific panel that knows about the hill + per-tick token. */}
        {isKoth ? (
          <KothChallengePanel gameId={gameId} challengeId={challenge?.id ?? 0} active={Boolean(modalProps.opened)} />
        ) : (
          <AdChallengePanel
            gameId={gameId}
            challengeId={challenge?.id ?? 0}
            active={Boolean(modalProps.opened)}
            selfHosted={challenge?.adSelfHosted === true}
            stateOwner={adStateOwner}
            onPatchUnlockResult={showPatchUnlockResult}
            focusAfterPatchUnlock={typeof focusAfterVerdict === 'object' ? focusAfterVerdict?.kind : undefined}
          />
        )}
        {eventAction}
      </Stack>
    ) : (
      <Stack gap="xs" className={classes.footer}>
        {readOnlyArchive &&
          gameId &&
          challenge?.type === ChallengeType.AttackDefense &&
          !!challenge.id &&
          !challenge.adSelfHosted &&
          modalProps.opened && (
            <AdPatchArchive key={`${gameId}:${challenge.id}`} gameId={gameId} challengeId={challenge.id} />
          )}
        {(withAttachment || withInstance || withDeadline) && (
          <>
            <Divider mb={attemptsInfo ? '0.2rem' : undefined} />
            {attachment}
            {instance}
            {deadline}
          </>
        )}
        {/* A&D/KotH shown as a post-end practice container: keep the team's
          defended-service backup (snapshot) download available here. */}
        {isPracticeContainer && gameId && (
          <AdChallengePanel
            gameId={gameId}
            challengeId={challenge?.id ?? 0}
            active={Boolean(modalProps.opened)}
            stateOwner={adStateOwner}
            selfHosted={challenge?.adSelfHosted === true}
            snapshotOnly
          />
        )}
        {!readOnlyArchive && (
          <>
            <Divider label={attemptsInfo} my={attemptsInfo ? '-0.4rem' : undefined} />
            <form
              data-guide="flag-submit"
              onSubmit={(e) => {
                e.preventDefault()
                if (!solved && canSubmitDespiteDeadline) {
                  onSubmitFlag()
                }
              }}
            >
              <Stack gap="xs">
                {(challenge?.solveReceiptMode ?? SolveReceiptMode.Disabled) !== SolveReceiptMode.Disabled && (
                  <Textarea
                    label={t('challenge.label.solve_receipt', 'Trusted solve receipt')}
                    description={t('challenge.content.solve_receipt', {
                      defaultValue:
                        'One-use proof from {{issuer}}. It is bound to this answer and expires after 10 minutes.',
                      issuer:
                        challenge?.receiptVerifierIdentity ??
                        t('common.label.not_available', 'the configured verifier'),
                    })}
                    required={challenge?.solveReceiptMode === SolveReceiptMode.Required}
                    minRows={2}
                    maxRows={4}
                    autosize
                    value={receiptProof}
                    disabled={inputDisabled}
                    onChange={setReceiptProof}
                    styles={{ input: { fontFamily: 'monospace', fontSize: 'var(--mantine-font-size-xs)' } }}
                  />
                )}
                <Group
                  justify="space-between"
                  gap="sm"
                  align="flex-end"
                  className={embedded ? classes.inlineSubmit : undefined}
                >
                  <FlagInput
                    challengeId={challenge?.id}
                    ref={flagInputRef}
                    data-autofocus={(focusAfterVerdict === 'wrong' && !inputDisabled) || undefined}
                    value={inputValue}
                    disabled={inputDisabled}
                    onChange={setFlag}
                  />
                  <Button miw="6rem" type="submit" disabled={inputDisabled} loading={submitting}>
                    {t('challenge.button.submit_flag')}
                  </Button>
                </Group>
              </Stack>
            </form>
          </>
        )}
        {reviewSection}
        {solved && solvedExtras}
        {eventAction}
      </Stack>
    )

  // A verdict is a separate layer, never a replacement for the challenge tree.
  // Keep Markdown, form state, scroll position and workspace geometry intact.
  let presentation
  if (drawer) {
    presentation = (
      <Drawer
        opened={modalProps.opened && presentationMounted}
        onClose={handleClose}
        position="right"
        size="min(38rem, 100vw)"
        title={title}
        closeButtonProps={{ 'aria-label': t('common.button.close', 'Close'), ref: closeButtonRef }}
        trapFocus={!flagVerdict}
        closeOnEscape={childDialogOpen ? false : modalProps.closeOnEscape}
        closeOnClickOutside={childDialogOpen ? false : modalProps.closeOnClickOutside}
        inert={childDialogOpen}
      >
        {content}
        {footer}
      </Drawer>
    )
  } else if (embedded) {
    presentation = modalProps.opened ? (
      <section
        ref={inlinePanelRef}
        tabIndex={0}
        className={classes.inlinePanel}
        data-continuous={isAd || undefined}
        aria-labelledby="competition-challenge-title"
        data-challenge-detail
        data-motion="surface"
        inert={childDialogOpen}
      >
        {isAd ? (
          <header className={classes.competitionHeader}>
            <h2 ref={panelHeadingRef} tabIndex={-1} id="competition-challenge-title" className={classes.inlineTitle}>
              {competitionTitle}
            </h2>
            <ActionIcon onClick={handleClose} ref={closeButtonRef} aria-label={t('common.button.close', 'Close')}>
              <Icon path={mdiClose} size={1} aria-hidden="true" />
            </ActionIcon>
          </header>
        ) : (
          <header className={classes.inlineHeader}>
            <div className={classes.orbitArt} aria-hidden="true">
              <i />
              <i />
              <i />
            </div>
            <Group justify="space-between" wrap="nowrap" pos="relative">
              <Group gap="xs" wrap="nowrap">
                {cateData && <Icon path={cateData.icon} size={1.1} aria-hidden="true" />}
                <Text size="sm">{cateData?.name} · Jeopardy</Text>
              </Group>
              <ActionIcon onClick={handleClose} ref={closeButtonRef} aria-label={t('common.button.close', 'Close')}>
                <Icon path={mdiClose} size={1} />
              </ActionIcon>
            </Group>
            <Title
              ref={panelHeadingRef}
              tabIndex={-1}
              id="competition-challenge-title"
              order={2}
              className={classes.inlineTitle}
            >
              {challenge?.title ?? ''}
            </Title>
            <Group gap="lg" mt="sm" pos="relative">
              <Text fw={650}>
                {readOnlyArchive
                  ? t('challenge.content.archived', 'ARCHIVED')
                  : t('game.arena.point_count', '{{count}} points', { count: challenge?.score ?? 0 })}
              </Text>
              {typeof solverTotal === 'number' && (
                <Text size="sm" c="dimmed">
                  {t('game.arena.solve_count', '{{count}} solves', { count: solverTotal })}
                </Text>
              )}
            </Group>
            <Group gap={5} mt="xs" pos="relative">
              <Icon path={solved ? mdiCheck : mdiCircleOutline} size={0.8} aria-hidden="true" />
              <Text size="sm">
                {solved ? t('common.workspace.solved', 'Solved') : t('game.arena.unsolved', 'Unsolved')}
              </Text>
            </Group>
          </header>
        )}
        <div className={classes.inlineBody}>{content}</div>
        {footer}
      </section>
    ) : null
  } else {
    presentation = (
      <Modal.Root
        size="min(46rem, calc(100vw - 1.5rem))"
        {...modalProps}
        opened={modalProps.opened && presentationMounted}
        onClose={handleClose}
        closeOnEscape={childDialogOpen ? false : modalProps.closeOnEscape}
        closeOnClickOutside={childDialogOpen ? false : modalProps.closeOnClickOutside}
        trapFocus={flagVerdict ? false : modalProps.trapFocus}
        centered
        classNames={classes}
      >
        {withOverlay && <Modal.Overlay {...overlayProps} />}
        <Modal.Content inert={childDialogOpen}>
          <div className={classes.header}>
            <Modal.Title>{title}</Modal.Title>
            {withCloseButton && (
              <Modal.CloseButton
                {...closeButtonProps}
                ref={closeButtonRef}
                aria-label={closeButtonProps?.['aria-label'] ?? t('common.button.close', 'Close')}
              />
            )}
          </div>
          <Modal.Body>{content}</Modal.Body>
          {footer}
        </Modal.Content>
      </Modal.Root>
    )
  }

  return (
    <>
      <SourceHistoryOpenContext.Provider value={setHistoryOpen}>
        <ZipDirectoryContext.Provider value={directoryControl}>{presentation}</ZipDirectoryContext.Provider>
      </SourceHistoryOpenContext.Provider>
      {/* The drawer, inline panel and phone dialog can replace each other during rotation. */}
      {directoryOpen && (
        <ZipDirectory
          {...directory}
          close={() => directoryControl.withdraw(directory.serviceId)}
        />
      )}
      {reportOpen && gameId && challenge?.id && !testInstance && !readOnlyArchive && (
        <ReportProblem
          key={`${gameId}:${challenge.id}`}
          challenge={{
            gameId,
            challengeId: challenge.id,
            title: challenge.title ?? '',
            onClose: () => {
              restoreChildFocus.current = 'report'
              setReportFor(undefined)
            },
          }}
        />
      )}
      <FlagVerdictDialog
        key={challenge?.id}
        verdict={modalProps.opened ? (flagVerdict ?? null) : null}
        challengeTitle={challenge?.title ?? ''}
        score={!gameEnded ? challenge?.score : undefined}
        onDismiss={dismissFlagVerdict}
      />
    </>
  )
}
