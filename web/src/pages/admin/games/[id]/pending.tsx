import { Badge, Button, Card, Group, SimpleGrid, Stack, Table, Text, Textarea, Title } from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiClose, mdiDeleteOutline, mdiMagnify } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import relativeTime from 'dayjs/plugin/relativeTime'
import { FC, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Empty } from '@Components/Empty'
import { RequestError } from '@Components/RequestError'
import { ChallengeAuditModal } from '@Components/admin/ChallengeAuditModal'
import { WithGameEditTab } from '@Components/admin/WithGameEditTab'
import { LoadingState } from '@Components/ui/LoadingState'
import { TableViewport } from '@Components/ui/TableViewport'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { showErrorMsg } from '@Utils/Shared'
import { OnceSWRConfig } from '@Hooks/useConfig'
import api, { PendingChallengeModel } from '@Api'
import directory from '@Styles/AdminDirectory.module.css'
import mobileClasses from '../../AdminMobileList.module.css'

dayjs.extend(relativeTime)

const PendingChallenges: FC = () => {
  const { id } = useParams()
  const gameId = parseInt(id ?? '-1')
  const { t } = useTranslation()
  const modals = useModals()
  const [busy, setBusy] = useState(false)

  const {
    data: pending,
    error,
    isValidating,
    mutate,
  } = api.edit.useEditListPendingChallenges(gameId, OnceSWRConfig, gameId > 0)

  const [auditTarget, setAuditTarget] = useState<{ id: number; title: string; submitter?: string | null } | null>(null)

  const onApprove = async (cId: number) => {
    setBusy(true)
    try {
      await api.edit.editApproveChallenge(gameId, cId)
      showNotification({
        color: 'teal',
        message: t('admin.notification.review.approved'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      mutate()
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setBusy(false)
    }
  }

  const onReject = (cId: number, title: string) => {
    let note = ''
    modals.openConfirmModal({
      ...confirmationProps(t, t('admin.button.review.reject')),
      title: t('admin.content.review.reject_title', { name: title }),
      children: (
        <Textarea
          label={t('admin.label.review.reject_note', 'Rejection note')}
          placeholder={t('admin.content.review.reject_note_placeholder')}
          onChange={(e) => (note = e.currentTarget.value)}
          minRows={3}
          autosize
        />
      ),
      confirmProps: { color: 'red' },
      onConfirm: async () => {
        setBusy(true)
        try {
          await api.edit.editRejectChallenge(gameId, cId, { note })
          showNotification({
            color: 'teal',
            message: t('admin.notification.review.rejected'),
            icon: <Icon path={mdiClose} size={1} />,
          })
          mutate()
        } catch (e) {
          showErrorMsg(e, t)
        } finally {
          setBusy(false)
        }
      },
    })
  }

  const onDelete = (row: PendingChallengeModel) => {
    modals.openConfirmModal({
      ...confirmationProps(t, t('admin.button.review.delete')),
      title: t('admin.content.review.delete_title', { name: row.title }),
      children: <Text size="sm">{t('admin.content.review.delete_warning')}</Text>,
      confirmProps: { color: 'red' },
      onConfirm: async () => {
        setBusy(true)
        try {
          await api.edit.editRemoveGameChallenge(gameId, row.id)
          showNotification({
            color: 'teal',
            message: t('admin.notification.review.deleted', { name: row.title }),
            icon: <Icon path={mdiDeleteOutline} size={1} />,
          })
          mutate()
        } catch (e) {
          showErrorMsg(e, t)
        } finally {
          setBusy(false)
        }
      },
    })
  }

  const status = (row: PendingChallengeModel) => {
    const rejected = row.reviewStatus === 'Rejected'
    return (
      <Badge size="sm" color={rejected ? 'red' : 'yellow'}>
        {rejected ? t('admin.content.review.badge.rejected') : t('admin.content.review.badge.pending')}
      </Badge>
    )
  }

  const actions = (row: PendingChallengeModel) => (
    <>
      <Button
        size="xs"
        variant="default"
        leftSection={<Icon path={mdiMagnify} size={0.8} aria-hidden="true" />}
        onClick={() => setAuditTarget({ id: row.id, title: row.title, submitter: row.submittedByUserName })}
      >
        {t('admin.button.review.audit')}
      </Button>
      <Button size="xs" color={ACTION_COLORS.positive} disabled={busy} onClick={() => onApprove(row.id)}>
        {t('admin.button.review.approve')}
      </Button>
      {row.reviewStatus !== 'Rejected' && (
        <Button
          size="xs"
          color={ACTION_COLORS.destructive}
          variant="subtle"
          disabled={busy}
          onClick={() => onReject(row.id, row.title)}
        >
          {t('admin.button.review.reject')}
        </Button>
      )}
      <Button
        size="xs"
        color={ACTION_COLORS.destructive}
        variant="subtle"
        leftSection={<Icon path={mdiDeleteOutline} size={0.8} aria-hidden="true" />}
        disabled={busy}
        onClick={() => onDelete(row)}
      >
        {t('admin.button.review.delete')}
      </Button>
    </>
  )

  const caption = t('admin.content.review.table_caption', 'Pending challenge submissions')
  return (
    <WithGameEditTab>
      <Stack gap="md" w="100%" miw={0}>
        <Group gap="xs">
          <Title order={2} size="h3">
            {t('admin.content.review.title')}
          </Title>
          {pending && (
            <Badge color="gray" variant="light">
              {pending.length}
            </Badge>
          )}
        </Group>
        {error != null && (
          <RequestError name={caption} retrying={isValidating} stale={Boolean(pending)} onRetry={() => mutate()} />
        )}
        {!pending && !error && <LoadingState height="12rem" />}
        {pending?.length === 0 && !error && (
          <Empty
            title={t('admin.content.review.empty.title')}
            description={t('admin.content.review.empty.description')}
          />
        )}
        {pending && pending.length > 0 && (
          <>
            <TableViewport label={caption} visibleFrom="lg" className={directory.table}>
              <Table stickyHeader highlightOnHover miw={900}>
                <Table.Caption className="app-sr-only">{caption}</Table.Caption>
                <Table.Thead>
                  <Table.Tr>
                    <Table.Th scope="col">{t('admin.content.review.column.title')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.status')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.submitter')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.submitted')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.category')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.type')}</Table.Th>
                    <Table.Th scope="col">{t('admin.content.review.column.actions')}</Table.Th>
                  </Table.Tr>
                </Table.Thead>
                <Table.Tbody>
                  {pending.map((row) => (
                    <Table.Tr key={row.id}>
                      <Table.Td miw="10rem" className={mobileClasses.detailValue}>
                        <Text fw={600} size="sm">
                          {row.title}
                        </Text>
                        {row.reviewNote && (
                          <Text size="xs" c="dimmed" lineClamp={2} title={row.reviewNote}>
                            {row.reviewNote}
                          </Text>
                        )}
                      </Table.Td>
                      <Table.Td>{status(row)}</Table.Td>
                      <Table.Td className={mobileClasses.detailValue}>{row.submittedByUserName ?? '—'}</Table.Td>
                      <Table.Td>{row.submittedAtUtc ? dayjs(row.submittedAtUtc).fromNow() : '—'}</Table.Td>
                      <Table.Td>{row.category}</Table.Td>
                      <Table.Td>{row.type}</Table.Td>
                      <Table.Td>
                        <Group gap="xs" wrap="nowrap" role="group" aria-label={row.title}>
                          {actions(row)}
                        </Group>
                      </Table.Td>
                    </Table.Tr>
                  ))}
                </Table.Tbody>
              </Table>
            </TableViewport>
            <SimpleGrid hiddenFrom="lg" cols={{ base: 1, sm: 2 }} spacing="sm" className={mobileClasses.mobileList}>
              {pending.map((row) => (
                <Card key={row.id} component="article" aria-label={row.title} p="sm" className={mobileClasses.card}>
                  <Stack gap="sm" h="100%">
                    <Group gap="xs" justify="space-between">
                      {status(row)}
                      <Text size="xs" c="dimmed">
                        {row.submittedAtUtc ? dayjs(row.submittedAtUtc).fromNow() : '—'}
                      </Text>
                    </Group>
                    <Stack gap={4} className={mobileClasses.detailValue}>
                      <Title order={3} size="h5">
                        {row.title}
                      </Title>
                      <Text size="sm">
                        {row.category} · {row.type}
                      </Text>
                      <Text size="sm" c="dimmed">
                        {t('admin.content.review.column.submitter')} · {row.submittedByUserName ?? '—'}
                      </Text>
                      {row.reviewNote && <Text size="sm">{row.reviewNote}</Text>}
                    </Stack>
                    <div role="group" aria-label={row.title} className={mobileClasses.reviewActions}>
                      {actions(row)}
                    </div>
                  </Stack>
                </Card>
              ))}
            </SimpleGrid>
          </>
        )}
      </Stack>
      <ChallengeAuditModal
        gameId={gameId}
        challengeId={auditTarget?.id ?? null}
        challengeTitle={auditTarget?.title}
        submitter={auditTarget?.submitter}
        opened={auditTarget != null}
        onClose={() => setAuditTarget(null)}
      />
    </WithGameEditTab>
  )
}

export default PendingChallenges
