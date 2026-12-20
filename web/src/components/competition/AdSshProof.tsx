import { Button, Stack, Text } from '@mantine/core'
import { type FormEvent, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import api, { type AdStateModel, type AdTeamServiceStateModel } from '@Api'
import { FlagInput } from '@Components/FlagInput'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import { useServerNow } from '@Utils/ServerClock'
import { showErrorMsg, showSuccessMsg } from '@Utils/Shared'

export function proofTime(state: AdStateModel, expiry: number, now: number) {
  const { roundStartedAt: start, roundEndsAt: end, currentRound: round } = state
  if (!start || !end || end <= start || expiry <= round) return null
  const clock = state.scoringPaused ? state.scoringPausedAt : now
  if (!clock || clock >= end) return null
  const seconds = Math.ceil((end - clock + (expiry - round - 1) * (end - start)) / 1000)
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
}

interface Props {
  gameId: number
  state: AdStateModel
  service: AdTeamServiceStateModel
  stale: boolean
  hasKey?: boolean
  available: boolean
  refresh: () => Promise<unknown>
}

function SshUnlockStatus({ service, state, available, hasKey }: Pick<Props, 'service' | 'state' | 'available' | 'hasKey'>) {
  const { t } = useTranslation()
  const now = useServerNow().valueOf()
  const expiry = service.sshProofExpiresAtRound
  const allowOwn = service.allowOwnFlagForSshUnlock === true
  const expired = service.sshProofExpired || (typeof expiry === 'number' && expiry <= state.currentRound)
  const valid = !expired && typeof expiry === 'number' && Number.isInteger(expiry) && expiry > state.currentRound
  const time = valid ? proofTime(state, expiry, now) : null
  const proofStatus = () => {
    if (expiry === undefined) {
      return t('game.ad.ssh.legacy', 'SSH requires a team key and a recent accepted flag. Live unlock status is unavailable.')
    }
    if (expired) return t('game.ad.ssh.proof_expired', 'Team SSH proof expired. Submit a fresh flag.')
    if (!valid) return t('game.ad.ssh.locked', 'SSH locked')
    if (!time) return t('game.ad.ssh.checking', 'Checking SSH status…')
    if (!available) return t('game.ad.ssh.endpoint', 'Flag accepted. Waiting for SSH connection details.')
    if (!hasKey) return t('game.ad.ssh.key', 'Flag accepted. Register a team SSH key in the Toolkit.')
    return t('game.ad.ssh.open', 'SSH unlocked')
  }
  return (
    <>
      <StatusAlert tone={expired ? 'warning' : valid && time && available && hasKey ? 'success' : 'info'} role="status">
        <Text fw={600} size="sm">
          {proofStatus()}
        </Text>
        {allowOwn
          ? t('game.ad.ssh.own_help', 'Submit a recent flag from your own service to unlock SSH for your team without scoring. Another team’s flag from this challenge also counts for points.')
          : t('game.ad.ssh.help', 'Submit another team’s flag from this challenge. The submission also counts for A&D scoring.')}
      </StatusAlert>
      {time && <Text size="sm" role="timer" aria-live="off">
        {t('game.ad.ssh.time', 'Flag proof expires at round {{expiry}} (about {{time}} left).', { expiry, time })}
      </Text>}
    </>
  )
}

export function AdSshProof({ gameId, service, state, stale, hasKey, available, refresh }: Props) {
  const { t } = useTranslation()
  const [value, setValue] = useState('')
  const [pending, setPending] = useState(false)
  const [result, setResult] = useState('')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  // Keep the draft scoped to this panel through a transient read failure.
  // Do not claim access, show an expiry or accept input from stale state.
  if (stale) return null
  const requiresProof = service.sshRequiresFlag === true
  const allowOwn = requiresProof && service.allowOwnFlagForSshUnlock === true
  const disabled = state.scoringPaused || !state.flagsReady || state.currentRound < 1
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (disabled || !value.trim() || request.current) return
    const controller = new AbortController()
    request.current = controller
    setPending(true)
    setResult('')
    try {
      const data = assertJsonResponse(await api.game.gameAdSubmit(gameId, {
        flags: [value.trim()],
        ...(allowOwn ? { sshChallengeId: service.challengeId } : {}),
      }, { signal: controller.signal }))
      if (controller.signal.aborted) return
      const status = Array.isArray(data?.results) && data.results.length === 1 ? data.results[0]?.status : undefined
      const responses = new Map([
        ['accepted', requiresProof
          ? t('game.ad.ssh.accepted', 'Flag accepted. Checking SSH access for this challenge.')
          : t('game.event.answer.accepted', 'Flag accepted')],
        ['ssh_proof', t('game.ad.ssh.own_recorded', 'Team SSH proof accepted. No points awarded.')],
        ['duplicate', requiresProof
          ? t('game.ad.ssh.duplicate', 'Your team already submitted this flag. Its expiry stays the same.')
          : t('game.ad.ssh.already_scored', 'Your team already submitted this flag.')],
        ['wrong', t('game.ad.ssh.wrong', 'Flag not recognized. Check the value and try again.')],
        ['expired', t('game.ad.ssh.expired', 'Flag expired. Submit a more recent flag.')],
        ['self_attack', allowOwn
          ? t('game.ad.ssh.own_retry', 'Use a recent flag from your service issued after own-flag SSH unlock was enabled.')
          : t('game.ad.ssh.self', 'That’s your own flag. Use a flag from another team.')],
        ['rejected', t('game.ad.ssh.rejected', 'Check the flag format and try again.')],
        ['paused', t('game.ad.ssh.paused', 'Scoring is paused. Try again when it resumes.')],
        ['not_started', t('game.ad.ssh.start', 'Wait for scoring to start.')],
        ['ended', t('game.ad.ssh.end', 'The competition has ended.')],
      ])
      const message = status && (status !== 'ssh_proof' || allowOwn) && responses.get(status)
      if (!message) throw new Error('Unexpected submission response')
      setResult(message)
      if (status === 'accepted' || status === 'duplicate' || status === 'ssh_proof') {
        setValue('')
        if (status !== 'duplicate') showSuccessMsg(message)
        // Ordinary scoring has no proof or key state to refresh.
        if (!requiresProof) return
        await refresh().catch(() => {
          if (!controller.signal.aborted) setResult(t('game.ad.ssh.retry', 'Submission recorded. Waiting for the next SSH status update.'))
        })
      }
    } catch (error) {
      if (!controller.signal.aborted) showErrorMsg(error, t)
    } finally {
      if (!controller.signal.aborted) {
        request.current = null
        setPending(false)
      }
    }
  }
  return (
    <Stack gap="xs">
      {requiresProof && <SshUnlockStatus service={service} state={state} available={available} hasKey={hasKey} />}
      {disabled && <Text size="sm">{state.scoringPaused
        ? t('game.ad.ssh.paused', 'Scoring is paused. Try again when it resumes.')
        : t('game.ad.ssh.wait', 'Wait for round flags to be ready.')}</Text>}
      <form onSubmit={submit} aria-busy={pending}>
        <Stack gap="xs">
          <FlagInput masked challengeId={service.challengeId} value={value} readOnly={pending}
            onChange={e => { setValue(e.currentTarget.value); setResult('') }} />
          <Button type="submit" loading={pending} disabled={disabled || !value.trim()}>
            {t('game.ad.ssh.submit', 'Submit flag')}
          </Button>
        </Stack>
      </form>
      {result && <Text size="sm" role="status">{result}</Text>}
    </Stack>
  )
}
