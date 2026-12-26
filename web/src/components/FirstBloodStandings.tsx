import { Accordion, Group, SimpleGrid, Stack, Text } from '@mantine/core'
import { FC } from 'react'
import { useTranslation } from 'react-i18next'
import { LoadingState } from '@Components/ui/LoadingState'
import { StatusAlert } from '@Components/ui/StatusAlert'
import type { CombinedScoreboardModel } from '@Hooks/useGame'

type Winner = { name: string; firstBloods: number; rank: number }

function teamStandings(items: CombinedScoreboardModel['items']): Winner[] {
  const teams = items
    .filter((team) => team.firstBloods)
    .map(({ name, firstBloods }) => ({ name, firstBloods: firstBloods ?? 0, rank: 0 }))
    .sort((a, b) => b.firstBloods - a.firstBloods || a.name.localeCompare(b.name))
  teams.forEach((team, index) => {
    const previous = teams[index - 1]
    team.rank = previous?.firstBloods === team.firstBloods ? previous.rank : index + 1
  })
  return teams
}

const Winners: FC<{ title: string; rows: Winner[] }> = ({ title, rows }) => {
  const { t } = useTranslation()
  return (
    <Stack gap={4} style={{ minWidth: 0 }}>
      <Text fw={700} size="sm">{title}</Text>
      {rows.map((row) => (
        <Group key={row.name} gap="sm" wrap="nowrap">
          <Text size="sm" c="dimmed">#{row.rank}</Text>
          <Text size="sm" style={{ flex: 1, overflowWrap: 'anywhere' }}>{row.name}</Text>
          <Text size="sm" fw={700}>{row.firstBloods}</Text>
        </Group>
      ))}
      {!rows.length && <Text size="sm" c="dimmed">{t('game.recognition.empty', 'No credits yet')}</Text>}
    </Stack>
  )
}

export const FirstBloodStandings: FC<{
  open: boolean
  onChange: (open: boolean) => void
  board?: CombinedScoreboardModel
  error?: unknown
}> = ({ open, onChange, board, error }) => {
  const { t } = useTranslation()
  return (
    <Accordion value={open ? 'winners' : null} onChange={(value) => onChange(value === 'winners')} variant="contained">
      <Accordion.Item value="winners">
        <Accordion.Control>{t('game.recognition.title', 'First blood standings')}</Accordion.Control>
        <Accordion.Panel>
          {open && (board ? (
            <Stack gap="xs">
              <Text size="sm" c="dimmed">
                {t('game.recognition.note', 'One credit per challenge. Shared submissions count for the team only.')}
              </Text>
              <SimpleGrid cols={{ base: 1, sm: 2 }}>
                <Winners title={t('game.recognition.teams', 'Teams')} rows={teamStandings(board.items)} />
                <Winners title={t('game.recognition.players', 'Players')} rows={board.individualFirstBloods ?? []} />
              </SimpleGrid>
            </Stack>
          ) : error ? (
            <StatusAlert tone="error">{t('game.recognition.unavailable', 'Standings are unavailable.')}</StatusAlert>
          ) : <LoadingState />)}
        </Accordion.Panel>
      </Accordion.Item>
    </Accordion>
  )
}
