import { Button } from '@mantine/core'
import { mdiAccountGroupOutline } from '@mdi/js'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Empty } from '@Components/Empty'

export function EventTeamsEmpty({ gameId, task }: { gameId: number; task: 'operations' | 'writeups' }) {
  const { t } = useTranslation()
  return (
    <Empty
      mdiPath={mdiAccountGroupOutline}
      title={t('admin.organizer.noTeams')}
      description={t(`admin.organizer.${task}`)}
      action={
        <Button component={Link} to={`/admin/games/${gameId}/review`}>
          {t('admin.organizer.reviewTeams')}
        </Button>
      }
    />
  )
}
