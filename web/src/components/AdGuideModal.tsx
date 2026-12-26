import { sshCommand } from '@Utils/AdSshEndpoint'
import {
  Accordion,
  Anchor,
  Box,
  Button,
  Code,
  CopyButton,
  Divider,
  Group,
  List,
  ModalProps,
  ScrollArea,
  Stack,
  Switch,
  Tabs,
  Text,
  Textarea,
  ThemeIcon,
  Title,
} from '@mantine/core'
import { useDisclosure } from '@mantine/hooks'
import { showNotification } from '@mantine/notifications'
import {
  mdiCheck,
  mdiConsole,
  mdiContentCopy,
  mdiCounter,
  mdiCubeOutline,
  mdiDelete,
  mdiDownload,
  mdiKeyChain,
  mdiKeyOutline,
  mdiRestart,
  mdiShieldHalfFull,
  mdiSwordCross,
  mdiToolboxOutline,
  mdiUpload,
} from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { AccessibleModal as Modal } from '@Components/AccessibleModal'
import { AdTokenOwner, usePersonalSubmissionToken, AdTokenSection, AdVpnSection, AdTokenRevealModal } from '@Components/AdToolkitSections'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { adSubmitCurl, adUnknownFlagsResponse } from '@Utils/AdSubmissionExamples'
import { eventChallengeHash } from '@Utils/ChallengeLinks'
import {
  claimPlayerCredentialOperation,
  clearPlayerCredentialOperation,
  ownsPlayerCredentialResult,
  parsePlayerCredentialRevision,
  playerCredentialIntent,
  playerCredentialOperationStorageKey,
  playerCredentialOperationWasRejected,
  playerCredentialRevisionSignalKey,
  playerCredentialStorage,
  publishPlayerCredentialRevision,
  withPlayerCredentialLock,
} from '@Utils/PlayerCredentialOperations'
import { showErrorMsg } from '@Utils/Shared'
import { useViewerIdentity } from '@Utils/ViewerIdentity'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api from '@Api'
import misc from '@Styles/Misc.module.css'

interface AdToolkitModalProps extends ModalProps {
  gameId: number
  tokenOwner: AdTokenOwner
  patchChallenges?: { id: number; title: string }[]
  sshEnabled?: boolean
}

/**
 * Player-facing toolkit for Attack &amp; Defense. Single modal that bundles
 * the actionable pieces (team API token, VPN config download) with the
 * reference docs (rules, scoring math, container ops, do/don't). Renamed
 * from "Player Guide" because half the content is interactive rather than
 * read-only.
 */
export const AdGuideModal: FC<AdToolkitModalProps> = ({
  gameId,
  tokenOwner,
  patchChallenges = [],
  sshEnabled,
  ...modalProps
}) => {
  const { t } = useTranslation()
  const { scope } = useViewerIdentity()
  const [personal, setPersonal] = useState(false)
  const personalOwner = usePersonalSubmissionToken(gameId, personal && modalProps.opened)
  const activeSshViewerScope = useRef(scope)
  activeSshViewerScope.current = scope
  const {
    adTokenHint,
    rotating,
    freshToken,
    storedToken,
    forgetToken,
    tokenModalOpen,
    closeTokenModal,
    onRotate,
    revealSource,
  } = personal ? personalOwner : tokenOwner
  const { data: sshKey, mutate: mutateSshKey } = api.game.useAdGameGetSshKey(
    gameId,
    OnceSWRConfig,
    Boolean(modalProps.opened && gameId > 0 && sshEnabled)
  )

  const [sshTab, setSshTab] = useState<string>('paste')
  const [pastedPubkey, setPastedPubkey] = useState('')
  const [sshBusy, setSshBusy] = useState(false)
  const sshBusyRef = useRef(false)
  const sshResponseGeneration = useRef(0)
  const [freshPrivKey, setFreshPrivKey] = useState<{
    privateKey: string
    publicKey: string
    fingerprint: string
  } | null>(null)
  const [privKeyModalOpen, { open: openPrivKeyModal, close: closePrivKeyModal }] = useDisclosure(false)

  useEffect(() => {
    sshBusyRef.current = false
    sshResponseGeneration.current += 1
    setSshBusy(false)
    setFreshPrivKey(null)
    closePrivKeyModal()
  }, [closePrivKeyModal, gameId, scope])

  useEffect(() => {
    if (typeof window === 'undefined') return
    const signalKey = playerCredentialRevisionSignalKey(gameId, 'ad-ssh')
    const onStorage = (event: StorageEvent) => {
      if (event.key !== signalKey || !parsePlayerCredentialRevision(event.newValue)) return
      sshResponseGeneration.current += 1
      setFreshPrivKey(null)
      closePrivKeyModal()
      void mutateSshKey()
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [closePrivKeyModal, gameId, mutateSshKey])

  const runSshOperation = async <T extends { operationId: string; revision: number }>(
    intent: string,
    request: (operation: { operationId: string; expectedRevision: number }) => Promise<T>
  ) => {
    const storage = playerCredentialStorage()
    const viewerScopeAtStart = scope
    const key = playerCredentialOperationStorageKey(viewerScopeAtStart, gameId, 'ad-ssh')
    return withPlayerCredentialLock(key, async () => {
      const operation = claimPlayerCredentialOperation(storage, key, sshKey?.revision ?? 0, intent)
      try {
        // TypeScript's narrower callback type does not remove local metadata.
        // Project the wire fields so strict credential endpoints never receive it.
        const result = await request({
          operationId: operation.operationId,
          expectedRevision: operation.expectedRevision,
        })
        if (activeSshViewerScope.current !== viewerScopeAtStart) {
          throw new Error('An SSH credential response for an older account was ignored')
        }
        if (!ownsPlayerCredentialResult(storage, key, operation, result)) {
          throw new Error('A stale SSH credential response was ignored')
        }
        clearPlayerCredentialOperation(storage, key, operation.operationId)
        publishPlayerCredentialRevision(storage, playerCredentialRevisionSignalKey(gameId, 'ad-ssh'), {
          operationId: result.operationId,
          revision: result.revision,
        })
        return result
      } catch (error) {
        if (playerCredentialOperationWasRejected(error)) {
          clearPlayerCredentialOperation(storage, key, operation.operationId)
        }
        throw error
      }
    })
  }

  const onUploadSshKey = async () => {
    const publicKey = pastedPubkey.trim()
    if (!publicKey || sshBusyRef.current) return
    sshBusyRef.current = true
    setSshBusy(true)
    const generation = ++sshResponseGeneration.current
    try {
      const intent = await playerCredentialIntent('upload', publicKey)
      await runSshOperation(intent, async (operation) => {
        const { data } = await api.game.adGameUploadSshKey(gameId, { publicKey, ...operation })
        return data
      })
      if (generation !== sshResponseGeneration.current) return
      setPastedPubkey('')
      setFreshPrivKey(null)
      closePrivKeyModal()
      await mutateSshKey()
      showNotification({
        color: 'teal',
        message: t('game.notification.ad.ssh.uploaded', 'SSH public key registered'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (e) {
      await mutateSshKey().catch(() => undefined)
      showErrorMsg(e, t)
    } finally {
      sshBusyRef.current = false
      setSshBusy(false)
    }
  }

  const onGenerateSshKey = async () => {
    if (sshBusyRef.current) return
    sshBusyRef.current = true
    setSshBusy(true)
    const generation = ++sshResponseGeneration.current
    try {
      const data = await runSshOperation('generate', async (operation) => {
        const response = await api.game.adGameGenerateSshKey(gameId, operation)
        return response.data
      })
      if (generation !== sshResponseGeneration.current) return
      setFreshPrivKey({ privateKey: data.privateKey, publicKey: data.publicKey, fingerprint: data.fingerprint })
      openPrivKeyModal()
      await mutateSshKey()
    } catch (e) {
      await mutateSshKey().catch(() => undefined)
      showErrorMsg(e, t)
    } finally {
      sshBusyRef.current = false
      setSshBusy(false)
    }
  }

  const onRevokeSshKey = async () => {
    if (sshBusyRef.current) return
    sshBusyRef.current = true
    setSshBusy(true)
    const generation = ++sshResponseGeneration.current
    try {
      await runSshOperation('revoke', async (operation) => {
        const response = await api.game.adGameRevokeSshKey(gameId, operation)
        return response.data
      })
      if (generation !== sshResponseGeneration.current) return
      setFreshPrivKey(null)
      await mutateSshKey()
      showNotification({
        color: 'orange',
        message: t('game.notification.ad.ssh.revoked', 'SSH key revoked'),
      })
    } catch (e) {
      await mutateSshKey().catch(() => undefined)
      showErrorMsg(e, t)
    } finally {
      sshBusyRef.current = false
      setSshBusy(false)
    }
  }

  const downloadPrivKey = () => {
    if (!freshPrivKey) return
    const blob = new Blob([freshPrivKey.privateKey], { type: 'application/x-pem-file' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = `rsctf-ad-game${gameId}.key`
    a.click()
    URL.revokeObjectURL(url)
  }

  const command = sshCommand(null, sshKey?.jumpHost)
  const sshExample = command ? `${command} -i ~/.ssh/your-key` : null

  const apiUrl = `${typeof window !== 'undefined' ? window.location.origin : ''}/api/Game/${gameId}/Ad`

  // The DB stores only an HMAC hash of the token, so the live UI never
  // has the plaintext after the rotation modal closes — only the
  // `ad_aDQR…ykTM` recognizer hint. Putting that hint into the curl
  // example is misleading (users copy + paste and get 401). Use the
  // session-fresh plaintext if we still have it; otherwise emit a
  // placeholder + a note so it's obvious they need to drop their saved
  // token in.
  const exampleBearer = freshToken ?? storedToken ?? '<your-token>'

  const curlExample = adSubmitCurl(apiUrl, exampleBearer)
  const responseExample = JSON.stringify(adUnknownFlagsResponse, null, 2)

  const teamBearer = tokenOwner.freshToken ?? tokenOwner.storedToken ?? '<team-token>'
  const targetsCurlExample = [`curl -sS ${apiUrl}/Targets \\`, `  -H "Authorization: Bearer ${teamBearer}"`].join(
    '\n'
  )

  const targetsResponseExample = `{
  "currentRound": 7,
  "challenges": [
    {
      "challengeId": 76,
      "title": "Test A&D — nginx",
      "tickSeconds": 60,
      "teams": [
        { "participationId": 2, "teamName": "Team Bravo",
          "division": null, "ip": "172.0.9.4", "port": 80,
          "lastCheckStatus": "Ok" },
        { "participationId": 3, "teamName": "Team Charlie",
          "division": null, "ip": "172.0.9.5", "port": 80,
          "lastCheckStatus": "Mumble" }
      ]
    }
  ]
}`

  return (
    <>
      <Modal
        size="48rem"
        closeButtonProps={{ 'aria-label': t('common.button.close', 'Close') }}
        centered
        title={
          <Group gap="sm">
            <ThemeIcon variant="light" color="red" size="lg">
              <Icon path={mdiToolboxOutline} size={1} />
            </ThemeIcon>
            <Title order={4}>{t('game.content.ad.guide.title', 'Attack & Defense — Toolkit')}</Title>
          </Group>
        }
        {...modalProps}
        trapFocus={!tokenModalOpen && !privKeyModalOpen}
        closeOnEscape={!tokenModalOpen && !privKeyModalOpen}
      >
        <ScrollArea h="70vh" scrollbarSize={6}>
          <Stack gap="md" pr="sm">
            <Text size="sm" c="dimmed">
              {t(
                'game.content.ad.guide.intro',
                'Manage your API tokens, VPN access and service settings.'
              )}
            </Text>

            <Accordion variant="separated" defaultValue={['token', 'vpn']} radius="md" chevronPosition="left" multiple>
              {patchChallenges.length > 0 && (
                <Accordion.Item value="patch-service">
                  <Accordion.Control>{t('game.ad.patch.open_service', 'Patch your service')}</Accordion.Control>
                  <Accordion.Panel>
                    <Stack align="flex-start" gap="xs">
                      {patchChallenges.map((challenge) => (
                        <Anchor
                          key={challenge.id}
                          href={eventChallengeHash(
                            challenge.id,
                            challenge.title,
                            typeof window === 'undefined' ? '' : window.location.hash
                          )}
                          onClick={modalProps.onClose}
                        >
                          {challenge.title}
                        </Anchor>
                      ))}
                    </Stack>
                  </Accordion.Panel>
                </Accordion.Item>
              )}
              {/* TOKEN — shared with KotH (see AdToolkitSections) */}
              <AdTokenSection
                scopeControl={
                  <Switch
                    label={t('game.recognition.personal', 'Personal submission token')}
                    checked={personal}
                    disabled={rotating}
                    onChange={(event) => setPersonal(event.currentTarget.checked)}
                  />
                }
                hint={adTokenHint}
                rotating={rotating}
                onRotate={() => void onRotate('ad')}
                storedToken={storedToken}
                onForget={forgetToken}
                title={t('game.content.ad.guide.token.title', 'Your API token')}
                intro={personal
                  ? t('game.recognition.personal_note', 'Only for A&D submissions. Captures credit you and your team. Keep this token private.')
                  : t('game.recognition.team_note', 'Shared team token for A&D and KotH. Captures credit only the team. Rotation affects everyone.')}

                currentLabel={personal ? t('game.recognition.personal', 'Personal submission token') : t('game.recognition.shared', 'Shared team token')}
              />

              {/* VPN — shared with KotH (see AdToolkitSections) */}
              <AdVpnSection
                gameId={gameId}
                title={t('game.content.ad.guide.vpn.title', 'VPN config')}
                intro={t(
                  'game.content.ad.guide.vpn.intro',
                  'Per-user WireGuard config. The first download generates a fresh keypair + assigns you an IP from the game subnet; subsequent downloads return the same file. Drop the .conf into wg-quick (or wireguard-tools / the WireGuard app) to join the A&D network.'
                )}
                linuxHint={t(
                  'game.content.ad.guide.vpn.linux_hint',
                  'Linux: sudo wg-quick up ./ad-game-….conf. macOS / Windows: import via the official WireGuard app.'
                )}
              />

              {/* SSH */}
              {sshEnabled ? (
                <Accordion.Item value="ssh">
                  <Accordion.Control icon={<Icon path={mdiConsole} size={1} color="var(--mantine-color-grape-6)" />}>
                    <Text fw={600}>{t('game.content.ad.guide.ssh.title', 'Shell access (SSH)')}</Text>
                  </Accordion.Control>
                  <Accordion.Panel>
                    <Stack gap="sm">
                      <Text size="sm">
                        {t(
                          'game.content.ad.guide.ssh.intro',
                          "Use your registered SSH key and the challenge ID to open your team's shell. If the challenge requires flag proof, submit a valid flag for that challenge in the flag submission form. SSH access lasts while the accepted flag is current. Hosted ZIP challenges use the patch controls."
                        )}
                      </Text>

                      <Group justify="space-between" wrap="wrap" gap="xs">
                        <Group gap="xs">
                          <Text size="sm" fw={600}>
                            {t('game.content.ad.guide.ssh.current', 'Your registered key')}:
                          </Text>
                          {sshKey?.exists ? (
                            <Group gap={4}>
                              <Text size="sm" className={misc.ffmono}>
                                {sshKey.fingerprint}
                              </Text>
                              <Text size="xs" c="dimmed">
                                ({sshKey.algorithm}
                                {sshKey.platformGenerated &&
                                  t('game.content.ad.guide.ssh.generated_tag', ', platform-generated')}
                                )
                              </Text>
                            </Group>
                          ) : (
                            <Text size="sm" c="dimmed">
                              {t('game.content.ad.guide.ssh.no_key', 'No key yet')}
                            </Text>
                          )}
                        </Group>
                        {sshKey?.exists && (
                          <Button
                            size="xs"
                            variant="default"
                            color="red"
                            leftSection={<Icon path={mdiDelete} size={0.7} />}
                            loading={sshBusy}
                            onClick={onRevokeSshKey}
                          >
                            {t('game.button.ad.ssh.revoke', 'Revoke')}
                          </Button>
                        )}
                      </Group>
                      {sshKey?.exists && sshKey.lastUsedAt && (
                        <Text size="xs" c="dimmed">
                          {t('game.content.ad.last_used', 'Last used')}: {dayjs(sshKey.lastUsedAt).fromNow()}
                        </Text>
                      )}

                      <Divider />

                      <Tabs value={sshTab} onChange={(v) => v && setSshTab(v)}>
                        <Tabs.List>
                          <Tabs.Tab value="paste" leftSection={<Icon path={mdiKeyOutline} size={0.8} />}>
                            {t('game.content.ad.guide.ssh.tab_paste', 'Paste public key')}
                          </Tabs.Tab>
                          <Tabs.Tab value="generate" leftSection={<Icon path={mdiKeyChain} size={0.8} />}>
                            {t('game.content.ad.guide.ssh.tab_generate', 'Generate keypair')}
                          </Tabs.Tab>
                        </Tabs.List>

                        <Tabs.Panel value="paste" pt="sm">
                          <Stack gap="xs">
                            <Text size="xs" c="dimmed">
                              {t(
                                'game.content.ad.guide.ssh.paste_hint',
                                'Run `cat ~/.ssh/id_ed25519.pub` (or id_rsa.pub) locally and paste the single line below. The private half never leaves your machine.'
                              )}
                            </Text>
                            <Textarea
                              label={t('game.content.ad.guide.ssh.public_key_label', 'SSH public key')}
                              value={pastedPubkey}
                              onChange={(e) => setPastedPubkey(e.currentTarget.value)}
                              placeholder="ssh-ed25519 AAAAC3NzaC1lZDI1NTE5... your-comment"
                              minRows={2}
                              maxRows={4}
                              autosize
                              styles={{ input: { fontFamily: 'monospace', fontSize: '0.75rem' } }}
                            />
                            <Group justify="flex-end">
                              <Button
                                size="xs"
                                leftSection={<Icon path={mdiUpload} size={0.8} />}
                                loading={sshBusy}
                                disabled={!pastedPubkey.trim()}
                                onClick={onUploadSshKey}
                              >
                                {sshKey?.exists
                                  ? t('game.button.ad.ssh.replace', 'Replace')
                                  : t('game.button.ad.ssh.upload', 'Upload')}
                              </Button>
                            </Group>
                          </Stack>
                        </Tabs.Panel>

                        <Tabs.Panel value="generate" pt="sm">
                          <Stack gap="xs">
                            <Text size="xs" c="dimmed">
                              {t(
                                'game.content.ad.guide.ssh.generate_hint',
                                "Less secure (the private key crosses the network once). Useful if you don't have ssh-keygen locally, e.g. on Windows without WSL. Downloads a .key file you save and pass to ssh -i."
                              )}
                            </Text>
                            <Group justify="flex-end">
                              <Button
                                size="xs"
                                leftSection={<Icon path={mdiKeyChain} size={0.8} />}
                                loading={sshBusy}
                                onClick={onGenerateSshKey}
                              >
                                {t('game.button.ad.ssh.generate', 'Generate ed25519 keypair')}
                              </Button>
                            </Group>
                          </Stack>
                        </Tabs.Panel>
                      </Tabs>

                      <Divider />

                      <Text size="sm" fw={600}>
                        {t('game.content.ad.guide.ssh.connect', 'Connect')}
                      </Text>
                      <Code block tabIndex={0} className={misc.ffmono} style={{ fontSize: '0.75rem' }}>
                        {sshExample ?? t('game.ad.ssh.unconfigured', 'The SSH address is unavailable. Ask the organizer to check the SSH endpoint.')}
                      </Code>
                      <Group justify="flex-end">
                        {sshExample && <CopyButton value={sshExample}>
                          {({ copied, copy }) => (
                            <Button
                              size="xs"
                              variant="subtle"
                              leftSection={<Icon path={mdiContentCopy} size={0.7} />}
                              onClick={copy}
                            >
                              {copied ? t('game.tooltip.copy.copied', 'Copied') : t('common.button.copy', 'Copy')}
                            </Button>
                          )}
                        </CopyButton>}
                      </Group>
                      <Text size="xs" c="dimmed">
                        {t(
                          'game.content.ad.guide.ssh.connect_hint',
                          'Replace <challenge-id> with the numeric id from the challenge card (visible in the URL and the "SSH access" hint inside each challenge). The username doubles as the target selector — `ssh 76@host` lands in your team\'s container for challenge 76.'
                        )}
                      </Text>
                    </Stack>
                  </Accordion.Panel>
                </Accordion.Item>
              ) : (
                <StatusAlert tone="info">
                  {sshEnabled === false
                    ? t(
                        'game.content.ad.guide.zip_only',
                        'This event uses ZIP patches only. Open your challenge, unlock ZIP patching, then upload a patch. Participant SSH access is disabled.'
                      )
                    : t(
                        'game.content.ad.guide.patch_access_loading',
                        'Checking event patch access. Reopen the Toolkit if this message persists.'
                      )}
                </StatusAlert>
              )}

              {/* ROUNDS */}
              <Accordion.Item value="rounds">
                <Accordion.Control icon={<Icon path={mdiSwordCross} size={1} color="var(--mantine-color-red-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.rounds.title', 'Rounds & flags')}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <List size="sm" spacing={4}>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.rounds.tick',
                        'A round (tick) is the scoring unit. Length is set once for the whole event (the operator sets it — typically 60–180s).'
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.rounds.plant',
                        'At each tick the platform writes a fresh flag into your container (the "current flag"). You can see it in the challenge modal — protect it.'
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.rounds.lifetime',
                        'Old flags stay valid for N ticks (default 5). After that they expire and cannot be accepted as scoring evidence.'
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.rounds.warmup',
                        'Round 0 is warmup — no scoring yet, just make sure your service is up.'
                      )}
                    </List.Item>
                  </List>
                </Accordion.Panel>
              </Accordion.Item>

              {/* SCORING */}
              <Accordion.Item value="scoring">
                <Accordion.Control icon={<Icon path={mdiCounter} size={1} color="var(--mantine-color-teal-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.scoring.title', 'How scoring works')}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <Stack gap="sm">
                    <Text size="sm">
                      {t(
                        'game.content.ad.guide.scoring.intro',
                        'The official scoreboard settles accepted outcomes per service inside equal-budget epochs:'
                      )}
                    </Text>
                    <List size="sm" spacing="xs">
                      <List.Item icon={<Icon path={mdiSwordCross} size={0.8} color="var(--mantine-color-teal-6)" />}>
                        <Text component="span" fw={600} c="teal">
                          {t('game.content.ad.guide.scoring.attack_label', 'Attack')}:
                        </Text>{' '}
                        <Code className={misc.ffmono}>A = min(1, C + 0.25H)</Code>{' '}
                        {t(
                          'game.content.ad.guide.scoring.attack',
                          'C is your accepted-capture coverage over the frozen opponent roster. H adds a bounded capturer-count rarity fraction. An accepted submission records evidence immediately, but it has no standalone point value; the epoch settles all outcomes together.'
                        )}
                      </List.Item>
                      <List.Item icon={<Icon path={mdiShieldHalfFull} size={0.8} color="var(--mantine-color-red-6)" />}>
                        <Text component="span" fw={600} c="red">
                          {t('game.content.ad.guide.scoring.defense_label', 'Defense')}:
                        </Text>{' '}
                        <Code className={misc.ffmono}>D = protected pairs / eligible pairs</Code>.{' '}
                        {t(
                          'game.content.ad.guide.scoring.defense',
                          'Every exact healthy custom-check flag creates one pair per frozen opponent. Each distinct capturer removes only its own protected pair. An unstolen pair is observable non-capture, not proof that an exploit was attempted.'
                        )}
                      </List.Item>
                      <List.Item icon={<Icon path={mdiCounter} size={0.8} color="var(--mantine-color-blue-6)" />}>
                        <Text component="span" fw={600} c="blue">
                          {t('game.content.ad.guide.scoring.sla_label', 'SLA')}:
                        </Text>{' '}
                        <Code className={misc.ffmono}>R = checker credit / service ticks</Code>.{' '}
                        {t(
                          'game.content.ad.guide.scoring.sla',
                          'A clean passing check earns 1.0, recovery earns 0.5, and a failed or missing check earns 0. InternalError carries the last scored non-infrastructure result after startRound; if none exists, that challenge-round sample is void for the full roster.'
                        )}
                      </List.Item>
                    </List>
                    <Divider />
                    <Text size="sm" fw={600}>
                      {t(
                        'game.content.ad.guide.scoring.total_formula',
                        'Service = 100 × R × (0.40A + 0.40D + 0.20√(A×D)); normalized service weights form the epoch score, and finalized epochs determine official rank.'
                      )}
                    </Text>
                  </Stack>
                </Accordion.Panel>
              </Accordion.Item>

              {/* TARGETS */}
              <Accordion.Item value="targets">
                <Accordion.Control icon={<Icon path={mdiSwordCross} size={1} color="var(--mantine-color-red-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.targets.title', 'Find your targets')}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <Stack gap="sm">
                    <Text size="sm">
                      {t(
                        'game.content.ad.guide.targets.intro',
                        "A&D is attack-first — you need to know every other team's container IP per service. This endpoint is the canonical list. Excludes your own team and waits until the warmup round has elapsed (currentRound > 0)."
                      )}
                    </Text>
                    <Text size="sm" fw={600}>
                      {t('game.content.ad.guide.targets.request', 'List request')}
                    </Text>
                    <Code block className={misc.ffmono} style={{ fontSize: '0.75rem' }}>
                      {targetsCurlExample}
                    </Code>
                    {!freshToken && adTokenHint?.exists && (
                      <Text size="xs" c="orange">
                        {t(
                          'game.content.ad.guide.token_placeholder_note',
                          'Replace <your-token> with the full ad_… string shown when you rotated. The hint above (e.g. ad_aDQR…ykTM) is just a recognizer — the server never has the full token after rotation.'
                        )}
                      </Text>
                    )}
                    <Group justify="space-between">
                      <Text size="sm" c="dimmed">
                        {t(
                          'game.content.ad.guide.targets.poll_note',
                          'Poll once per round (~tickSeconds). Container IPs are stable across rounds unless a team Resets or an admin Stops the container — then a fresh IP shows up here within ~15s.'
                        )}
                      </Text>
                      <CopyButton value={targetsCurlExample}>
                        {({ copied, copy }) => (
                          <Button
                            size="xs"
                            variant="subtle"
                            leftSection={<Icon path={mdiContentCopy} size={0.7} />}
                            onClick={copy}
                          >
                            {copied
                              ? t('game.tooltip.copy.copied', 'Copied')
                              : t('game.button.ad.copy_curl', 'Copy curl')}
                          </Button>
                        )}
                      </CopyButton>
                    </Group>
                    <Text size="sm" fw={600}>
                      {t('game.content.ad.guide.targets.response', 'Response shape')}
                    </Text>
                    <Code block className={misc.ffmono} style={{ fontSize: '0.75rem' }}>
                      {targetsResponseExample}
                    </Code>
                    <Text size="sm" c="dimmed">
                      {t(
                        'game.content.ad.guide.targets.tip',
                        "lastCheckStatus tells you which targets are healthy: Ok / Mumble / Offline. Prioritize Ok ones — Offline containers won't accept your exploit, and Mumble usually means the service is broken in a way that won't expose the flag."
                      )}
                    </Text>
                  </Stack>
                </Accordion.Panel>
              </Accordion.Item>

              {/* SUBMIT */}
              <Accordion.Item value="submit">
                <Accordion.Control icon={<Icon path={mdiContentCopy} size={1} color="var(--mantine-color-grape-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.submit.title', 'How to submit captured flags')}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <Stack gap="sm">
                    <Text size="sm">
                      {t(
                        'game.content.ad.guide.submit.api_only',
                        'Flag submission is API-only — there is no web form for A&D. Your exploit scripts batch the flags they collected and POST them in one request.'
                      )}
                    </Text>
                    <Text size="sm" fw={600}>
                      {t('game.content.ad.guide.submit.request', 'Submit request')}
                    </Text>
                    <Text size="sm">
                      {t(
                        'game.content.ad.guide.submit.grammar',
                        'A&D flags are exactly flag{ followed by 32 ASCII characters from A–Z, a–z, 0–9, underscore (_) or hyphen (-), then }. No spaces or extra characters.'
                      )}
                    </Text>
                    <Text size="sm" c="dimmed">
                      {t(
                        'game.content.ad.guide.submit.fake_examples',
                        'These examples are fake but correctly formatted. Unknown flags return HTTP 200 with acceptedCount 0, status wrong, and no explanatory message. Replace them with captured flags to submit real evidence.'
                      )}
                    </Text>
                    <Code block className={misc.ffmono} style={{ fontSize: '0.75rem' }}>
                      {curlExample}
                    </Code>
                    {!freshToken && adTokenHint?.exists && (
                      <Text size="xs" c="orange">
                        {t(
                          'game.content.ad.guide.token_placeholder_note',
                          'Replace <your-token> with the full ad_… string shown when you rotated. The hint above (e.g. ad_aDQR…ykTM) is just a recognizer — the server never has the full token after rotation.'
                        )}
                      </Text>
                    )}
                    <Group justify="space-between">
                      <Text size="sm" c="dimmed">
                        {t(
                          'game.content.ad.guide.submit.batch_note',
                          'Pass 1 to 100 flag strings per request. Results return in input order so you can correlate.'
                        )}
                      </Text>
                      <CopyButton value={curlExample}>
                        {({ copied, copy }) => (
                          <Button
                            size="xs"
                            variant="subtle"
                            leftSection={<Icon path={mdiContentCopy} size={0.7} />}
                            onClick={copy}
                          >
                            {copied
                              ? t('game.tooltip.copy.copied', 'Copied')
                              : t('game.button.ad.copy_curl', 'Copy curl')}
                          </Button>
                        )}
                      </CopyButton>
                    </Group>
                    <Text size="sm" fw={600}>
                      {t('game.content.ad.guide.submit.response', 'Response shape')}
                    </Text>
                    <Code block className={misc.ffmono} style={{ fontSize: '0.75rem' }}>
                      {responseExample}
                    </Code>
                    <Text size="sm" c="dimmed">
                      {t(
                        'game.content.ad.guide.submit.statuses',
                        'Per-flag status is one of: accepted | duplicate | wrong | expired | self_attack | not_started | ended | paused | rejected. Accepted flags become epoch evidence; the submit response does not assign immediate points.'
                      )}
                    </Text>
                  </Stack>
                </Accordion.Panel>
              </Accordion.Item>

              {/* CONTAINER */}
              <Accordion.Item value="container">
                <Accordion.Control icon={<Icon path={mdiCubeOutline} size={1} color="var(--mantine-color-violet-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.container.title', 'Your container')}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <List size="sm" spacing={4}>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.container.ip',
                        "The challenge modal shows your container IP:port — that's where checks run and where attackers point their exploits."
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.container.flag_file',
                        "The live flag is rewritten every round at the path in the RSCTF_FLAG_FILE environment variable. Read it fresh from $RSCTF_FLAG_FILE on every request (don't cache it)."
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.container.flag_env',
                        'Hosted services receive only the file path. Start the service even if the file is empty or missing during warmup. RSCTF_FLAG is reserved for the checker.'
                      )}
                    </List.Item>
                    <List.Item>
                      {sshEnabled
                        ? t(
                            'game.content.ad.guide.container.patch',
                            'Keep a copy of your SSH patches outside the container. Hosted A&D ZIP-patch services are stateless. Replacing the container discards local edits and runtime data.'
                          )
                        : t(
                            'game.content.ad.guide.container.zip_patch',
                            'Keep a local copy of your patch ZIP. Saving and building a revision leaves your live service unchanged until you deploy it.'
                          )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.container.supervisor',
                        "Your service runs under a supervisor (PID 1). If the service process crashes — or you restart it — it comes back automatically and your patches stay. Restarting the service is safe; but don't kill PID 1 (the supervisor): that drops the box back to the base image."
                      )}
                    </List.Item>
                    <List.Item>
                      {t(
                        'game.content.ad.guide.container.reset',
                        'Wait 30 seconds between ZIP deployments. Starter resets have a separate cooldown, usually five minutes. You can restore the previous image as soon as the current change finishes.'
                      )}
                    </List.Item>
                  </List>
                </Accordion.Panel>
              </Accordion.Item>

              {/* DO / DON'T */}
              <Accordion.Item value="do_dont">
                <Accordion.Control icon={<Icon path={mdiRestart} size={1} color="var(--mantine-color-gray-6)" />}>
                  <Text fw={600}>{t('game.content.ad.guide.do_dont.title', "Do / Don't")}</Text>
                </Accordion.Control>
                <Accordion.Panel>
                  <Stack gap="xs">
                    <Text size="sm" fw={600} c="teal">
                      {t('game.content.ad.guide.do_dont.do', 'Do')}
                    </Text>
                    <List size="sm" spacing={2}>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.do_patch',
                          'Patch your service before the first attack lands.'
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.do_automate',
                          'Automate flag submission — paste into a loop that fetches the current flag from each target and POSTs the batch.'
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.do_monitor',
                          'Watch your check status badge — if it goes Mumble/Offline you are losing SLA every tick.'
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.do_reapply',
                          'Re-apply your patches after any reset — a reset reverts to the pristine, vulnerable image.'
                        )}
                      </List.Item>
                    </List>
                    <Text size="sm" fw={600} c="red" mt="xs">
                      {t('game.content.ad.guide.do_dont.dont', "Don't")}
                    </Text>
                    <List size="sm" spacing={2}>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.dont_share',
                          'Share your flags or your token with other teams — operators detect it and apply penalties.'
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.dont_dos',
                          "DoS another team's service or the checker infrastructure — instant DQ."
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.dont_break',
                          'Patch in a way that breaks the legit check (returns 500 to the checker) — you lose SLA equivalent to being offline.'
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.dont_hardcode',
                          "Hard-code the path or cache the flag — read $RSCTF_FLAG_FILE fresh each request, or you'll serve a stale flag and fail the check."
                        )}
                      </List.Item>
                      <List.Item>
                        {t(
                          'game.content.ad.guide.do_dont.dont_kill_pid1',
                          'Kill PID 1 (the supervisor) in your box — it resets you to the base image and wipes your patches.'
                        )}
                      </List.Item>
                    </List>
                  </Stack>
                </Accordion.Panel>
              </Accordion.Item>
            </Accordion>

            <Text size="xs" c="dimmed" ta="center">
              {t('game.content.ad.guide.footer', 'Endpoint base: ')}
              <Anchor href={apiUrl} target="_blank" rel="noreferrer" className={misc.ffmono}>
                {apiUrl}
              </Anchor>
            </Text>
          </Stack>
        </ScrollArea>
      </Modal>

      {/* Fresh-token reveal — shared with KotH (see AdToolkitSections). */}
      <AdTokenRevealModal
        opened={tokenModalOpen && revealSource === 'ad'}
        onClose={closeTokenModal}
        freshToken={freshToken}
        title={personal ? t('game.recognition.personal', 'Personal submission token') : t('game.content.ad.token_modal.title', 'Your new A&D API token')}
        warning={t(
          'game.content.ad.token_modal.warning',
          'Copy this token now. It is kept only in this page session for the command examples; the platform stores only a hash and cannot show it after the page closes. The previous token (if any) has been invalidated.'
        )}
      />

      {/* Generated SSH keypair reveal — private key shown ONCE */}
      <Modal
        opened={privKeyModalOpen}
        closeButtonProps={{ 'aria-label': t('common.button.close', 'Close') }}
        size="lg"
        onClose={() => {
          closePrivKeyModal()
          setFreshPrivKey(null)
        }}
        title={t('game.content.ad.ssh_modal.title', 'Your new SSH keypair')}
        centered
      >
        <Stack gap="sm">
          <StatusAlert tone="warning">
            {t(
              'game.content.ad.ssh_modal.warning',
              'Download the private key now — it will not be shown again. Save it somewhere ssh-agent can find it (e.g. ~/.ssh/) and chmod 600.'
            )}
          </StatusAlert>
          <Text size="xs" fw={600}>
            {t('game.content.ad.ssh_modal.fingerprint', 'Fingerprint')}
          </Text>
          <Code className={misc.ffmono}>{freshPrivKey?.fingerprint}</Code>
          <Text size="xs" fw={600}>
            {t('game.content.ad.ssh_modal.private', 'Private key (PEM, OpenSSH format)')}
          </Text>
          <Box style={{ position: 'relative' }}>
            <Code
              block
              tabIndex={0}
              className={misc.ffmono}
              style={{ maxHeight: 220, overflow: 'auto', fontSize: '0.7rem' }}
            >
              {freshPrivKey?.privateKey}
            </Code>
          </Box>
          <Group justify="flex-end">
            <CopyButton value={freshPrivKey?.privateKey ?? ''}>
              {({ copied, copy }) => (
                <Button
                  variant="default"
                  leftSection={<Icon path={copied ? mdiCheck : mdiContentCopy} size={0.8} />}
                  onClick={copy}
                >
                  {copied ? t('game.tooltip.copy.copied', 'Copied') : t('game.button.ad.ssh.copy_private', 'Copy')}
                </Button>
              )}
            </CopyButton>
            <Button leftSection={<Icon path={mdiDownload} size={0.8} />} onClick={downloadPrivKey}>
              {t('game.button.ad.ssh.download_key', 'Download .key')}
            </Button>
            <Button
              variant="default"
              onClick={() => {
                closePrivKeyModal()
                setFreshPrivKey(null)
              }}
            >
              {t('common.modal.confirm', 'Confirm')}
            </Button>
          </Group>
        </Stack>
      </Modal>
    </>
  )
}
