import { useTranslation } from 'react-i18next'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { isTeamInviteDestination } from '@Utils/TeamInvite'

export function InvitationNotice({ from }: { from: string }) {
  const { t } = useTranslation()
  return isTeamInviteDestination(from) ? (
    <StatusAlert tone="info">
      {t(
        'team.invitation.sign_in',
        'You have a team invitation. Sign in or create an account, then confirm Join. Your invitation is saved in this link.'
      )}
    </StatusAlert>
  ) : null
}
