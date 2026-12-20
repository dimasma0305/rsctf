import { HeadlessMantineProvider } from '@mantine/core'
import i18next from 'i18next'
import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { I18nextProvider } from 'react-i18next'
import { SWRConfig } from 'swr'
import type { AdPatchBuild } from '@Api'
import { AdPatchBuildAction } from './AdPatchBuildAction'
import { DeploymentContext } from './ServiceReplacement'

const render = async (values: Partial<AdPatchBuild>, blockedBy?: string) => {
  const i18n = i18next.createInstance()
  await i18n.init({ lng: 'en', resources: { en: { translation: {} } } })
  const data: AdPatchBuild = {
    available: true,
    status: 'Queued',
    attempt: 'attempt',
    staged: false,
    canActivate: false,
    active: false,
    ...values,
  }
  const key = '/api/game/1/ad/challenges/10/patch-revisions/1/build?service=20&commit=commit'
  return renderToStaticMarkup(
    createElement(
      HeadlessMantineProvider,
      null,
      createElement(
        I18nextProvider,
        { i18n },
        createElement(
          SWRConfig,
          { value: { provider: () => new Map(), fallback: { [key]: data } } },
          createElement(
            DeploymentContext.Provider,
            { value: { blockedBy, deploy: async () => assert.fail('render must not deploy') } },
            createElement(AdPatchBuildAction, {
              gameId: 1,
              challengeId: 10,
              serviceId: 20,
              revision: 1,
              commitId: 'commit',
            })
          )
        )
      )
    )
  )
}

test('queued and building revisions show progress without a deployment action', async () => {
  for (const [snapshot, text] of [
    [{ status: 'Queued' }, 'Build queued'],
    [{ status: 'Building', phase: 'Preparing' }, 'Preparing verified build inputs'],
    [{ status: 'Building', phase: 'Building' }, 'Building in an isolated container'],
    [{ status: 'Building', phase: 'Verifying' }, 'Verifying the built image'],
  ] as const) {
    const html = await render(snapshot)
    assert.ok(html.includes(text))
    assert.doesNotMatch(html, /Deploy revision|Build revision/)
  }
  assert.match(await render({ status: 'Ready', staged: true, canActivate: true }), /Deploy revision 1/)
})

test('the pending service action takes precedence over an earlier deployable build response', async () => {
  const ready = { status: 'Ready', staged: true, canActivate: true } as const
  const pending = await render(ready, 'service-change')
  assert.match(pending, /aria-describedby="service-change"/)
  assert.match(pending, /<button[^>]*disabled/)
  assert.doesNotMatch(pending, /ready to deploy/i)
  const refreshed = await render(ready)
  assert.match(refreshed, /ready to deploy/i)
  assert.doesNotMatch(refreshed, /<button[^>]*disabled/)
})

test('a deployed revision stays live when a newer candidate replaces it', async () => {
  const live = await render({ status: 'Replaced', active: true })
  assert.match(live, /Your service is running this image/)
  assert.doesNotMatch(live, /Another revision|Build revision|Deploy revision/)
  assert.match(await render({ status: 'Replaced', active: false }), /Build revision 1/)
})

test('failure messages are fixed public explanations, never arbitrary server output', async () => {
  assert.match(await render({ status: 'Failed', failureCode: 'BuildTimeout' }), /five-minute limit/)
  for (const failureCode of ['private source at /root/secret', '__proto__', 'toString']) {
    const html = await render({ status: 'Failed', failureCode })
    assert.match(html, /Build failed/)
    assert.match(html, /Retry the build/)
    assert.ok(!html.includes(failureCode))
  }
})

test('build status displays bounded elapsed time and an explicit unavailable state', async () => {
  assert.match(await render({ elapsedMs: 158801 }), /Elapsed: 158 s/)
  assert.match(await render({ elapsedMs: -10 }), /Elapsed: 0 s/)
  for (const elapsedMs of [undefined, null, NaN, Infinity]) {
    assert.doesNotMatch(await render({ elapsedMs }), /Elapsed:/)
  }
  assert.match(await render({ available: false, status: null }), /Ask an organizer/)
})

test('image size and resource failures give distinct recovery guidance', async () => {
  for (const [failureCode, message] of [
    ['BaseImageTooLarge', 'approved build image exceeds'],
    ['OutputImageTooLarge', 'built image exceeds'],
    ['BuildStorageExceeded', 'storage budget'],
    ['BuildMemoryExceeded', 'memory budget'],
    ['BuildCapacityUnavailable', 'cannot safely fit'],
    ['BuildConfigurationInvalid', 'limits are inconsistent'],
  ]) {
    const html = await render({ status: 'Failed', failureCode })
    assert.ok(html.includes(message))
    assert.doesNotMatch(html, /Deploy revision/)
  }
})
