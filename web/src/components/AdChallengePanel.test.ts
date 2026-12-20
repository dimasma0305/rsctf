import { HeadlessMantineProvider } from '@mantine/core'
import { Window } from 'happy-dom'
import i18next from 'i18next'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { act, createElement } from 'react'
import { I18nextProvider } from 'react-i18next'
import { SWRConfig } from 'swr'
import api, { AdServiceDeliveryState, type AdStateModel } from '../Api'
import { installTestDom } from '../test/installDom'
import { AdChallengePanel, adServicePresentationState } from './AdChallengePanel'
import { cooldownDeadline } from './competition/ServiceCooldown'
import { proofTime } from './competition/AdSshProof'
import { sshCommand } from '../utils/AdSshEndpoint'

test('SSH uses the selected challenge and advertised port without inventing an endpoint', () => {
  assert.equal(sshCommand(8, '10.0.0.1:2222'), 'ssh 8@10.0.0.1 -p 2222')
  assert.equal(sshCommand(7, 'vpn.example:2223'), 'ssh 7@vpn.example -p 2223')
  for (const host of [undefined, null, '', 'host', 'host:0', 'host:65536', 'host;cmd:22']) {
    assert.equal(sshCommand(8, host), null)
  }
})

test('service cooldown stays anchored across polling offsets and respects partial samples', () => {
  const reset = 1700000000789
  for (const elapsed of [0, 3578, 11887, 299994]) {
    const remaining = 300 - Math.floor(elapsed / 1000)
    assert.equal(cooldownDeadline(reset, remaining, reset + elapsed), reset + 300000)
  }
  assert.equal(cooldownDeadline(null, 23, reset), reset + 23000)
})

const state: AdStateModel = {
  currentRound: 7,
  epochTicks: 12,
  startRound: 1,
  flagsReady: true,
  flagDeliveryFailures: 0,
  scoringPaused: false,
  services: [
    {
      adTeamServiceId: 91,
      challengeId: 7,
      challengeTitle: 'Service',
      containerIp: '10.13.40.8',
      containerPort: 8080,
      canReset: true,
      snapshotAvailable: true,
      deliveryState: AdServiceDeliveryState.Managed,
    },
  ],
}

const flush = async () => {
  for (let index = 0; index < 8; index += 1) await Promise.resolve()
}

test('SSH proof follows the planted round, pause clock and next poll at rollover', () => {
  const clock = { ...state, roundStartedAt: 1000, roundEndsAt: 121000 }
  assert.equal(proofTime(clock, 12, 1000), '10:00')
  assert.equal(proofTime(clock, 8, 120001), '0:01')
  assert.equal(proofTime(clock, 8, 121000), null)
  assert.equal(proofTime(clock, 7, 1000), null)
  assert.equal(proofTime({ ...clock, scoringPaused: true, scoringPausedAt: 61000 }, 8, 150000), '1:00')
})

test('A&D presentation states keep managed and BYOC lifecycle guidance distinct', () => {
  const base = state.services[0]
  assert.equal(adServicePresentationState(undefined, false), 'managed-absent')
  assert.equal(adServicePresentationState(base, false), 'managed')
  for (const invalid of [
    { containerIp: '  ' },
    { containerIp: 'bad host' },
    { containerPort: null },
    { containerPort: 0 },
    { containerPort: -1 },
    { containerPort: 0.5 },
    { containerPort: 65536 },
  ]) {
    assert.equal(adServicePresentationState({ ...base, ...invalid }, false), 'managed-absent')
  }
  assert.equal(adServicePresentationState(undefined, true), 'byoc-absent')
  assert.equal(
    adServicePresentationState(
      { ...base, selfHosted: true, deliveryState: AdServiceDeliveryState.ByocConnecting, containerIp: '', containerPort: 0 },
      true
    ),
    'byoc-absent'
  )
  assert.equal(
    adServicePresentationState(
      {
        ...base,
        selfHosted: true,
        deliveryState: AdServiceDeliveryState.ByocConnecting,
        containerIp: '10.13.0.7',
        containerPort: 31337,
        lastCheckStatus: null,
      },
      true
    ),
    'byoc-connecting'
  )
  assert.equal(
    adServicePresentationState(
      {
        ...base,
        selfHosted: true,
        deliveryState: AdServiceDeliveryState.ByocHealthy,
        containerIp: '10.13.0.7',
        containerPort: 31337,
        lastCheckStatus: 'Ok',
      },
      true
    ),
    'byoc-healthy'
  )
  assert.equal(
    adServicePresentationState(
      {
        ...base,
        selfHosted: true,
        deliveryState: AdServiceDeliveryState.ByocStale,
        containerIp: '10.13.0.9',
        containerPort: 31339,
        lastCheckStatus: 'Offline',
      },
      true
    ),
    'byoc-stale'
  )
})

test('BYOC downloads use the authenticated Event-VPN proof client instead of plain links', () => {
  const source = readFileSync('src/components/AdChallengePanel.tsx', 'utf8')
  assert.match(source, /api\.instance\.get\(`\/api\/Game\/\$\{gameId\}\/Ad\/Byoc\/\$\{kind\}\/\$\{challengeId\}`/)
  assert.match(source, /responseType: 'blob'/)
  assert.doesNotMatch(source, /href=\{`\/api\/Game\/\$\{gameId\}\/Ad\/Byoc\//)
})

test('A&D failures stay retryable and a missing BYOC row never requests managed provisioning', async () => {
  const browser = new Window({ url: 'https://rsctf.test/games/41/challenges' })
  const restoreDom = installTestDom(browser)
  const i18n = i18next.createInstance()
  await i18n.init({ lng: 'en', fallbackLng: 'en', resources: { en: { translation: {} } } })
  const permanentError = { response: { status: 403 } }
  const originalState = api.game.gameAdState
  const originalSshKey = api.game.adGameGetSshKey
  const originalRollback = api.game.gameAdRollbackService
  const gameApi = api.game as typeof api.game & {
    gameAdState: typeof api.game.gameAdState
    adGameGetSshKey: typeof api.game.adGameGetSshKey
  }
  let stateReads = 0
  gameApi.gameAdState = (async () => {
    stateReads += 1
    if (stateReads !== 4) throw permanentError
    return {
      status: 200,
      data: state,
      headers: { 'content-type': 'application/json' },
    }
  }) as typeof api.game.gameAdState
  gameApi.adGameGetSshKey = (async () => ({
    status: 200,
    data: { exists: false, algorithm: '', fingerprint: '', platformGenerated: false },
    headers: { 'content-type': 'application/json' },
  })) as typeof api.game.adGameGetSshKey

  const { createRoot } = await import('react-dom/client')
  ;(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true
  const mount = async (
    snapshotOnly: boolean,
    fallbackState?: AdStateModel,
    selfHosted = false,
    gameId = 41,
    challengeId = 7,
    adVpnEnabled = true
  ) => {
    const container = browser.document.createElement('div')
    browser.document.body.append(container)
    const root = createRoot(container)
    await act(async () => {
      root.render(
        createElement(
          HeadlessMantineProvider,
          null,
          createElement(
            I18nextProvider,
            { i18n },
            createElement(
              SWRConfig,
              {
                value: {
                  provider: () => new Map(),
                  dedupingInterval: 0,
                  fallback: {
                    '/api/config': { adVpnEnabled },
                    ...(fallbackState ? { [`/api/Game/${gameId}/Ad/State`]: fallbackState } : {}),
                  },
                },
              },
              createElement(AdChallengePanel, {
                gameId,
                challengeId,
                active: true,
                selfHosted,
                snapshotOnly,
              })
            )
          )
        )
      )
      await flush()
    })
    return { container, root }
  }

  let mounted = await mount(false)
  try {
    assert.ok(mounted.container.querySelector('[role="alert"]'))
    assert.match(mounted.container.textContent ?? '', /access was revoked/i)
    assert.ok(mounted.container.querySelector('button[aria-label="Retry A&D state"]'))

    await act(async () => mounted.root.unmount())
    mounted = await mount(false, undefined, true, 13, 50)
    const failedByocText = mounted.container.textContent ?? ''
    assert.match(failedByocText, /access was revoked/i)
    assert.match(failedByocText, /run sh setup-13-50\.sh/i)
    assert.doesNotMatch(failedByocText, /Waiting for your team|Ensure containers/i)
    assert.ok(mounted.container.querySelector('button'))
    assert.match(mounted.container.textContent ?? '', /Download setup script/)
    assert.match(mounted.container.textContent ?? '', /Bring your own service/)

    await act(async () => mounted.root.unmount())
    mounted = await mount(true)
    assert.ok(mounted.container.querySelector('[role="alert"]'), 'snapshot-only failures must not render nothing')
    const retry = mounted.container.querySelector<HTMLButtonElement>('button[aria-label="Retry A&D state"]')
    assert.ok(retry)

    await act(async () => {
      retry.click()
      await flush()
    })
    assert.equal(stateReads, 4, 'explicit Retry performs one fresh state read')
    assert.equal(mounted.container.querySelector('[role="alert"]'), null)
    assert.match(
      mounted.container.querySelector('button[aria-label="Download .tar.gz"]')?.textContent ?? '',
      /Download \.tar\.gz/
    )

    await act(async () => mounted.root.unmount())
    mounted = await mount(false, state)
    assert.match(mounted.container.textContent ?? '', /access was revoked/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /10\.13\.40\.8|Restore previous image/i)
    await act(async () => mounted.root.unmount())

    // Cached service data is usable only during a transient outage.
    gameApi.gameAdState = (async () => {
      throw { response: { status: 503 } }
    }) as typeof api.game.gameAdState
    mounted = await mount(false, {
      ...state,
      snapshotAt: 1_777_000_000_123,
      services: [{ ...state.services[0], currentFlag: 'stale-fixture', sshRequiresFlag: true, sshProofExpiresAtRound: 8 }],
    })
    assert.match(mounted.container.textContent ?? '', /could not be refreshed/i)
    assert.match(mounted.container.textContent ?? '', /Last updated \d{2}:\d{2}:\d{2}/)
    assert.equal(mounted.container.querySelector('button[aria-label="Copy IP:port"]'), null)
    assert.equal(mounted.container.querySelector('input[type="password"]'), null)
    assert.doesNotMatch(mounted.container.textContent ?? '', /SSH unlocked|SSH gateway|Defending|stale-fixture/)
    await act(async () => mounted.root.unmount())
    mounted = await mount(false, { ...state, services: [] })
    assert.match(mounted.container.textContent ?? '', /could not be refreshed/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Waiting for your team/i)
    assert.ok(mounted.container.querySelector('button[aria-label="Retry A&D state"]'))

    await act(async () => mounted.root.unmount())
    // Exact reported dev regression: game 13, challenge 50 is BYOC and has no
    // service row before its first agent enrollment.
    mounted = await mount(false, { ...state, services: [] }, true, 13, 50)
    const byocText = mounted.container.textContent ?? ''
    assert.match(byocText, /Docker Compose starts the service and reporting agent in the background/i)
    assert.doesNotMatch(byocText, /Waiting for your team|Ensure containers/i)
    assert.match(byocText, /Download setup script/)
    assert.match(mounted.container.textContent ?? '', /Bring your own service/)

    await act(async () => mounted.root.unmount())
    mounted = await mount(
      false,
      {
        ...state,
        services: [
          {
            ...state.services[0],
            selfHosted: true,
            deliveryState: AdServiceDeliveryState.ByocHealthy,
            containerIp: '10.13.0.7',
            containerPort: 31337,
            lastCheckStatus: 'Ok',
          },
        ],
      },
      true
    )
    assert.match(mounted.container.textContent ?? '', /BYOC service is online/i)

    await act(async () => mounted.root.unmount())
    mounted = await mount(
      false,
      {
        ...state,
        services: [
          {
            ...state.services[0],
            selfHosted: true,
            deliveryState: AdServiceDeliveryState.ByocConnecting,
            containerIp: '10.13.0.7',
            containerPort: 31337,
            lastCheckStatus: null,
          },
        ],
      },
      true
    )
    assert.match(mounted.container.textContent ?? '', /BYOC agent is connecting/i)
    assert.match(mounted.container.textContent ?? '', /You can close the setup terminal/i)

    await act(async () => mounted.root.unmount())
    mounted = await mount(
      false,
      {
        ...state,
        services: [
          {
            ...state.services[0],
            selfHosted: true,
            deliveryState: AdServiceDeliveryState.ByocStale,
            containerIp: '10.13.0.9',
            containerPort: 31339,
            lastCheckStatus: 'Offline',
          },
        ],
      },
      true
    )
    assert.match(mounted.container.textContent ?? '', /BYOC service needs attention/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Ensure containers/i)

    await act(async () => mounted.root.unmount())
    let freshState: AdStateModel = { ...state, services: [] }
    gameApi.gameAdState = (async () => ({
      status: 200, data: freshState, headers: { 'content-type': 'application/json' },
    })) as typeof api.game.gameAdState
    mounted = await mount(false, freshState)
    assert.doesNotMatch(mounted.container.textContent ?? '', /BYOC (?:agent|service)/i)
    assert.equal(mounted.container.querySelector('a[href*="/Ad/Byoc/"]'), null)
    assert.match(mounted.container.querySelector('[role="status"]')?.textContent ?? '', /appear here automatically/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Ensure containers/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Restore previous image/i)

    await act(async () => mounted.root.unmount())
    const pending = {
      ...state.services[0],
      containerIp: '',
      containerPort: 0,
      zipPatchEnabled: true,
      previousImageAvailable: true,
    }
    freshState = { ...state, services: [pending] }
    mounted = await mount(false, freshState)
    assert.match(mounted.container.textContent ?? '', /IP and port will appear here automatically/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Reset|Restore previous image|ZIP patch|SSH edit history/i)
    assert.equal(mounted.container.querySelector('button[aria-label="Copy IP:port"]'), null)

    await act(async () => mounted.root.unmount())
    freshState = { ...state, services: [{ ...pending, lastCheckStatus: 'Offline' }] }
    mounted = await mount(false, freshState)
    assert.match(mounted.container.textContent ?? '', /service is offline.*Report challenge/i)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Waiting for your team|Reset/i)

    const withPrevious = { ...state, services: [{ ...state.services[0], previousImageAvailable: true }] }
    freshState = withPrevious
    await act(async () => mounted.root.unmount())
    mounted = await mount(false, withPrevious, true)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Restore previous image/i)
    await act(async () => mounted.root.unmount())
    mounted = await mount(false, withPrevious)
    assert.equal(mounted.container.querySelector('button[aria-label="Copy IP:port"]')?.textContent, '10.13.40.8:8080')
    assert.doesNotMatch(mounted.container.textContent ?? '', /Last updated|service address changed/i)
    const restore = Array.from(mounted.container.querySelectorAll('button')).find(
      button => button.textContent === 'Restore previous image'
    )
    assert.ok(restore)
    const calls: unknown[][] = []
    api.game.gameAdRollbackService = (async (...args: Parameters<typeof originalRollback>) => {
      calls.push(args)
      return { data: { status: 'Succeeded', result: { reset: true } } }
    }) as typeof originalRollback
    await act(async () => { restore.click(); await flush() })
    assert.equal(calls.length, 1)
    assert.deepEqual(calls[0].slice(0, 2), [41, 91])
    assert.match(String(calls[0][2]), /^[0-9a-f-]{36}$/i)
    await act(async () => mounted.root.unmount())
    mounted = await mount(false, { ...state, services: [] }, true, 13, 50, false)
    assert.match(mounted.container.textContent ?? '', /WireGuard and BYOC setup are unavailable/)
    assert.doesNotMatch(mounted.container.textContent ?? '', /Download setup script|Bring your own service|run sh setup/i)
  } finally {
    api.game.gameAdRollbackService = originalRollback
    await act(async () => mounted.root.unmount())
    gameApi.gameAdState = originalState
    gameApi.adGameGetSshKey = originalSshKey
    delete (globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT
    await browser.happyDOM.close()
    restoreDom()
  }
})
