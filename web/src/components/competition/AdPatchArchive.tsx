import { Button, Group, Stack, Text } from '@mantine/core'
import { useCallback, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { SWRConfig } from 'swr'
import { assertJsonResponse } from '@Utils/ChallengePolling'
import { httpErrorStatus } from '@Utils/ProfileRetry'
import { useChallengePolling } from '@Hooks/useChallengePolling'
import { useUser } from '@Hooks/useUser'
import api, { type AdPublishedPatchChange } from '@Api'

type Cursor = { afterTeam: number; afterRevision: number }
type Props = { gameId: number; challengeId: number }
const privateCache = { provider: () => new Map() }

function lineRange(start: number, count: number) {
  return count === 1 ? String(start) : `${start}–${start + count - 1}`
}

function ChangedLines({
  oldStart,
  oldCount,
  newStart,
  newCount,
}: NonNullable<AdPublishedPatchChange['hunks']>[number]) {
  const { t } = useTranslation()
  if (!oldCount)
    return t('game.ad.patch.archive_insert', 'Added in revision · {{lines}}', { lines: lineRange(newStart, newCount) })
  if (!newCount)
    return t('game.ad.patch.archive_delete', 'Removed from starter · {{lines}}', {
      lines: lineRange(oldStart, oldCount),
    })
  return t('game.ad.patch.archive_replace', 'Starter {{before}} → revision {{after}}', {
    before: lineRange(oldStart, oldCount),
    after: lineRange(newStart, newCount),
  })
}

export function AdPatchArchive(props: Props) {
  const { user } = useUser()
  const [cursor, setCursor] = useState<Cursor>()
  const pageKey = `${user?.userId}:${cursor?.afterTeam ?? 0}:${cursor?.afterRevision ?? 0}`
  return (
    <SWRConfig key={pageKey} value={privateCache}>
      <Page {...props} cursor={cursor} setCursor={setCursor} />
    </SWRConfig>
  )
}

function Page({
  gameId,
  challengeId,
  cursor,
  setCursor,
}: Props & { cursor?: Cursor; setCursor: (cursor?: Cursor) => void }) {
  const { t } = useTranslation()
  const request = useCallback(
    async (signal: AbortSignal) =>
      assertJsonResponse(await api.game.getAdPatchArchive(gameId, challengeId, cursor ?? {}, { signal })),
    [gameId, challengeId, cursor]
  )
  const { data, error, mutate, isValidating } = useChallengePolling({
    key: `/api/game/${gameId}/ad/challenges/${challengeId}/patch-archive/${cursor?.afterTeam ?? 0}/${cursor?.afterRevision ?? 0}`,
    request,
    active: true,
    refreshInterval: 0,
  })
  if (error && [401, 403, 404].includes(httpErrorStatus(error) ?? 0)) return null
  if (error)
    return (
      <Button variant="subtle" onClick={() => void mutate()}>
        {t('game.ad.patch.archive_retry', 'Reload patch archive')}
      </Button>
    )
  if (!data || (!data.revisions.length && !cursor)) return null
  const last = data.revisions.at(-1)
  return (
    <section aria-label={t('game.ad.patch.archive', 'Deployed patches')}>
      <Text component="h3" size="sm" fw={600}>
        {t('game.ad.patch.archive', 'Deployed patches')}
      </Text>
      <Stack gap="xs">
        <Text size="sm">
          {t('game.ad.patch.archive_help', 'Changes from the starter for files selected by the organizer.')}
        </Text>
        {data.revisions.map((row) => (
          <div key={`${row.teamId}:${row.revision}`}>
            <Text fw={600}>
              {t('game.ad.patch.archive_revision', '{{team}} · Revision {{revision}}', {
                team: row.teamName,
                revision: row.revision,
              })}
            </Text>
            <ul>
              {row.changes.map((change) => (
                <li key={change.path}>
                  <code style={{ overflowWrap: 'anywhere' }}>{change.path}</code>
                  {' · '}
                  {change.kind === 'Deleted'
                    ? t('game.ad.patch.archive_deleted', 'Deleted')
                    : t('game.ad.patch.archive_modified', 'Modified')}
                  {!!change.hunks?.length && (
                    <details>
                      <summary>{t('game.ad.patch.archive_ranges', 'Changed lines')}</summary>
                      <ul>
                        {change.hunks.map((h) => (
                          <li key={`${h.oldStart}:${h.newStart}`}>
                            <ChangedLines {...h} />
                          </li>
                        ))}
                      </ul>
                    </details>
                  )}
                </li>
              ))}
            </ul>
          </div>
        ))}
        <Group>
          {cursor && (
            <Button variant="subtle" onClick={() => setCursor(undefined)}>
              {t('game.ad.patch.archive_first', 'First page')}
            </Button>
          )}
          {data.hasMore && last && (
            <Button
              variant="default"
              disabled={isValidating}
              onClick={() => setCursor({ afterTeam: last.teamId, afterRevision: last.revision })}
            >
              {t('game.ad.patch.archive_next', 'Next page')}
            </Button>
          )}
        </Group>
      </Stack>
    </section>
  )
}
