import {
  Button,
  Chip,
  Code,
  Divider,
  FileButton,
  Group,
  Input,
  List,
  Progress,
  ScrollArea,
  Stack,
  Text,
  TextInput,
  Title,
} from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiFlagOutline, mdiPuzzleEditOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, PropsWithChildren, useEffect, useId, useRef, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { Empty } from '@Components/Empty'
import { AttachmentRemoteEditModal } from '@Components/admin/AttachmentRemoteEditModal'
import { AttachmentUploadModal } from '@Components/admin/AttachmentUploadModal'
import { FlagCreateModal } from '@Components/admin/FlagCreateModal'
import { FlagEditPanel } from '@Components/admin/FlagEditPanel'
import { WithChallengeEdit } from '@Components/admin/WithChallengeEdit'
import { LoadingState } from '@Components/ui/LoadingState'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { createUuid } from '@Utils/Uuid'
import { challengeRevision, ChallengeMutationOperation, prepareChallengeMutation } from '@Utils/ChallengeMutation'
import { showErrorMsg } from '@Utils/Shared'
import { useDisplayInputStyles } from '@Utils/ThemeOverride'
import { useEditChallenge } from '@Hooks/useEdit'
import api, { Attachment, ChallengeType, FileType, FlagInfoModel, FlagPageModel } from '@Api'
import misc from '@Styles/Misc.module.css'

interface FlagEditProps {
  onDelete: (flag: FlagInfoModel) => void
  onFlagsChanged: () => void
  refreshToken: number
}

const FLAG_PAGE_SIZE = 100

const PagedFlagEditor: FC<
  Pick<FlagEditProps, 'onDelete' | 'refreshToken'> & { unifiedAttachment?: Attachment | null }
> = ({ onDelete, refreshToken, unifiedAttachment }) => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]
  const { challenge } = useEditChallenge(numId, numCId)
  const [page, setPage] = useState(1)
  const [result, setResult] = useState<FlagPageModel | null>(null)
  const [phase, setPhase] = useState<'loading' | 'ready' | 'error'>('loading')
  const [retry, setRetry] = useState(0)
  const { t } = useTranslation()

  useEffect(() => {
    const controller = new AbortController()
    setPhase('loading')
    void api.edit
      .editGetFlags(
        numId,
        numCId,
        { offset: (page - 1) * FLAG_PAGE_SIZE, limit: FLAG_PAGE_SIZE },
        { signal: controller.signal }
      )
      .then((response) => {
        if (controller.signal.aborted) return
        setResult(response.data)
        setPhase('ready')
      })
      .catch(() => {
        if (!controller.signal.aborted) setPhase('error')
      })
    return () => controller.abort()
  }, [numCId, numId, page, refreshToken, retry])

  const flags = result?.items ?? challenge?.flags ?? []
  const pageCount = Math.max(1, Math.ceil((result?.total ?? flags.length) / FLAG_PAGE_SIZE))

  useEffect(() => {
    if (page > pageCount) setPage(pageCount)
  }, [page, pageCount])

  return (
    <Stack gap="sm">
      {phase === 'ready' && !!result?.violationCount && (
        <StatusAlert tone="error" title={`${result.violationCount} legacy flag policy violation(s)`}>
          The migration detected non-canonical legacy flag data for this challenge. It remains unsafe to enable until
          those rows are corrected. The first {result.violations.length} violation(s) are shown below.
          <List size="sm" mt="xs">
            {result.violations.map((violation, index) => (
              <List.Item key={`${violation.violationType}-${violation.flagContextId ?? index}`}>
                {violation.violationType}: {violation.observedBytes} bytes
                {violation.flagContextId ? ` (flag row ${violation.flagContextId})` : ''}
              </List.Item>
            ))}
          </List>
        </StatusAlert>
      )}
      {phase === 'loading' ? (
        <LoadingState height="10rem" />
      ) : phase === 'error' ? (
        <StatusAlert
          tone="error"
          title={t('admin.content.games.challenges.flag.load_failed', 'Could not load flags')}
          action={
            <Button variant="default" size="xs" onClick={() => setRetry((count) => count + 1)}>
              {t('common.button.retry')}
            </Button>
          }
        />
      ) : flags.length ? (
        <ScrollArea.Autosize
          mah="clamp(18rem, calc(100dvh - 32rem), 52rem)"
          offsetScrollbars="present"
          viewportProps={{
            role: 'region',
            tabIndex: 0,
            'aria-label': t('admin.content.games.challenges.flag.title'),
          }}
        >
          <FlagEditPanel flags={flags} onDelete={onDelete} unifiedAttachment={unifiedAttachment} />
        </ScrollArea.Autosize>
      ) : (
        <Empty
          bordered
          mdiPath={mdiFlagOutline}
          title={t('admin.content.games.challenges.flag.empty.title')}
          description={t('admin.content.games.challenges.flag.empty.description')}
        />
      )}
      {pageCount > 1 && (
        <ResultPagination
          value={page}
          onChange={setPage}
          total={pageCount}
          label={t('admin.content.games.challenges.flag.title')}
          disabled={phase === 'loading'}
          withEdges
        />
      )}
    </Stack>
  )
}

const WrappingCode: FC<PropsWithChildren> = ({ children }) => (
  <Code style={{ overflowWrap: 'anywhere', whiteSpace: 'normal' }}>{children}</Code>
)

interface AttachmentTypeSelectorProps {
  value: FileType
  disabled: boolean
  onChange: (type: FileType) => void
  onConfirmClear: () => void
}

const AttachmentTypeSelector: FC<AttachmentTypeSelectorProps> = ({ value, disabled, onChange, onConfirmClear }) => {
  const { t } = useTranslation()
  const modals = useModals()
  const name = useId()
  const labelId = `${name}-label`
  const labels = {
    [FileType.None]: t('challenge.file_type.none'),
    [FileType.Local]: t('challenge.file_type.local'),
    [FileType.Remote]: t('challenge.file_type.remote'),
  }

  const selectType = (next: FileType) => {
    if (next === FileType.None) {
      modals.openConfirmModal({
        ...confirmationProps(t, t('admin.content.games.challenges.attachment.clear.title')),
        children: <Text size="sm">{t('admin.content.games.challenges.attachment.clear.description')}</Text>,
        onConfirm: onConfirmClear,
        confirmProps: { color: 'orange' },
      })
    } else {
      onChange(next)
    }
  }

  return (
    <Input.Wrapper
      label={t('admin.content.games.challenges.attachment.type')}
      labelElement="div"
      labelProps={{ id: labelId }}
      required
    >
      <Chip.Group value={value} onChange={selectType}>
        <Group role="radiogroup" aria-labelledby={labelId} aria-required="true" gap={6} wrap="wrap">
          {Object.values(FileType).map((type) => (
            <Chip key={type} name={name} value={type} disabled={disabled} size="sm">
              {labels[type]}
            </Chip>
          ))}
        </Group>
      </Chip.Group>
    </Input.Wrapper>
  )
}

// Single-attachment editor (upload local / set remote / clear), shared by the
// standard one-attachment challenges and the A&D/KotH path (which has no flag
// editor of its own — flags are engine-managed — but can still ship a file).
interface AttachmentEditorProps {
  disabled: boolean
  setDisabled: (disabled: boolean) => void
}

const AttachmentEditor: FC<AttachmentEditorProps> = ({ disabled, setDisabled }) => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]

  const { challenge, mutate } = useEditChallenge(numId, numCId)

  const [type, setType] = useState<FileType>(challenge?.attachment?.type ?? FileType.None)
  const [remoteUrl, setRemoteUrl] = useState(challenge?.attachment?.url ?? '')
  const [progress, setProgress] = useState(0)
  const uploadOperationRef = useRef<{ fileKey: string; id: string } | null>(null)

  const { t } = useTranslation()

  useEffect(() => {
    if (challenge) {
      setType(challenge.attachment?.type ?? FileType.None)
      setRemoteUrl(challenge.attachment?.url ?? '')
    }
  }, [challenge])

  const onConfirmClear = async () => {
    setDisabled(true)
    try {
      await api.edit.editUpdateAttachment(numId, numCId, { attachmentType: FileType.None })
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.challenges.attachment.updated'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      setType(FileType.None)
      if (challenge) mutate({ ...challenge, attachment: null })
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  const onUpload = async (file: File | null) => {
    if (!file) return
    setProgress(0)
    setDisabled(true)
    try {
      const fileKey = `${file.name}:${file.size}:${file.lastModified}`
      if (uploadOperationRef.current?.fileKey !== fileKey) {
        uploadOperationRef.current = { fileKey, id: createUuid() }
      }
      const res = await api.assets.assetsUpload(
        { files: [file] },
        { operationId: uploadOperationRef.current.id },
        {
          onUploadProgress: (e) => setProgress((e.loaded / (e.total ?? 1)) * 90),
        }
      )
      const remoteFile = res.data[0]
      setProgress(95)
      if (remoteFile) {
        await api.edit.editUpdateAttachment(numId, numCId, {
          attachmentType: FileType.Local,
          fileHash: remoteFile.hash,
          uploadId: remoteFile.uploadId,
        })
        uploadOperationRef.current = null
        mutate()
        showNotification({
          color: 'teal',
          message: t('admin.notification.games.challenges.attachment.updated'),
          icon: <Icon path={mdiCheck} size={1} />,
        })
      }
    } catch (err) {
      showErrorMsg(err, t)
    } finally {
      setProgress(0)
      setDisabled(false)
    }
  }

  const onRemote = async () => {
    if (!/^https?:\/\//i.test(remoteUrl.trim())) {
      showNotification({
        color: 'orange',
        message: t(
          'admin.notification.games.challenges.attachment.invalid_url',
          'Please enter a valid URL starting with http:// or https://'
        ),
      })
      return
    }
    setDisabled(true)
    try {
      await api.edit.editUpdateAttachment(numId, numCId, {
        attachmentType: FileType.Remote,
        remoteUrl: remoteUrl,
      })
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.challenges.attachment.updated'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  return (
    <Stack gap="sm" mt="md">
      <Title order={2}>{t('admin.content.games.challenges.attachment.title')}</Title>
      <AttachmentTypeSelector value={type} disabled={disabled} onChange={setType} onConfirmClear={onConfirmClear} />
      {type === FileType.Local && (
        <Group gap="xs">
          <FileButton onChange={onUpload} disabled={disabled}>
            {(props) => (
              <Button {...props} disabled={disabled} w={{ base: '100%', xs: 'auto' }}>
                {progress > 0
                  ? t('admin.button.challenges.attachment.uploading')
                  : t('admin.button.challenges.attachment.upload')}
              </Button>
            )}
          </FileButton>
          {progress > 0 && (
            <Progress value={progress} flex={1} aria-label={t('admin.button.challenges.attachment.uploading')} />
          )}
          {challenge?.attachment?.type === FileType.Local && challenge.attachment.url && (
            <Button
              component="a"
              variant="default"
              href={challenge.attachment.url}
              target="_blank"
              rel="noopener noreferrer"
              w={{ base: '100%', xs: 'auto' }}
            >
              {t('admin.content.games.challenges.attachment.link')}
            </Button>
          )}
        </Group>
      )}
      {type === FileType.Remote && (
        <Group gap="xs" align="end">
          <TextInput
            label={t('admin.content.games.challenges.attachment.link')}
            type="url"
            placeholder="https://…"
            disabled={disabled}
            value={remoteUrl}
            style={{ flex: '1 1 24rem', minWidth: 0 }}
            onChange={(e) => setRemoteUrl(e.target.value)}
          />
          <Button
            disabled={disabled || !/^https?:\/\//i.test(remoteUrl.trim())}
            w={{ base: '100%', xs: 'auto' }}
            onClick={onRemote}
          >
            {t('admin.button.challenges.attachment.save_url')}
          </Button>
        </Group>
      )}
    </Stack>
  )
}

// A&D / KotH: flags are engine-managed, but the challenge can still ship a
// downloadable attachment (e.g. the service source to attack + patch).
const AdEngineAttachment: FC = () => {
  const [disabled, setDisabled] = useState(false)
  const { t } = useTranslation()

  return (
    <Stack>
      <Stack gap={2} mt="md">
        <Title order={3}>
          {t('admin.content.games.challenges.flag.ad_engine.title', 'Flags are managed automatically')}
        </Title>
        <Text c="dimmed" size="sm">
          {t(
            'admin.content.games.challenges.flag.ad_engine.attachment_note',
            'Attack & Defense and King of the Hill generate per-team flags through the engine, so there is no static flag editor. You can still attach a file below (e.g. the service source) for players to download.'
          )}
        </Text>
      </Stack>
      <Divider />
      <AttachmentEditor disabled={disabled} setDisabled={setDisabled} />
    </Stack>
  )
}

// with only one attachment
const OneAttachmentWithFlags: FC<FlagEditProps> = ({ onDelete, onFlagsChanged, refreshToken }) => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]

  const { challenge, mutate } = useEditChallenge(numId, numCId)

  const [disabled, setDisabled] = useState(false)
  const [flagCreateModalOpen, setFlagCreateModalOpen] = useState(false)
  const [flagTemplate, setFlagTemplate] = useState(challenge?.flagTemplate ?? '')
  const flagTemplateOperation = useRef<ChallengeMutationOperation | null>(null)

  const { t } = useTranslation()

  useEffect(() => {
    if (challenge) setFlagTemplate(challenge.flagTemplate ?? '')
  }, [challenge])

  const onChangeFlagTemplate = async () => {
    if (flagTemplate === challenge?.flagTemplate) return
    setDisabled(true)

    try {
      const prepared = prepareChallengeMutation(
        { flagTemplate },
        challengeRevision(challenge),
        flagTemplateOperation.current
      )
      flagTemplateOperation.current = prepared.operation
      // allow empty flag template to be set (but not null or undefined)
      const updated = await api.edit.editUpdateGameChallenge(numId, numCId, prepared.payload)
      flagTemplateOperation.current = null
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.challenges.flag_template.updated'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      mutate(updated.data)
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  const willGenerate = <>&nbsp;{t('admin.content.games.challenges.flag.instructions.will_generate')}&nbsp;</>

  return (
    <Stack>
      <AttachmentEditor disabled={disabled} setDisabled={setDisabled} />
      <Group justify="space-between" wrap="wrap" mt="md">
        <Title order={2}>{t('admin.content.games.challenges.flag.title')}</Title>
        {challenge?.type === ChallengeType.DynamicContainer ? (
          <Button w={{ base: '100%', xs: 'auto' }} disabled={disabled} onClick={onChangeFlagTemplate}>
            {t('admin.button.challenges.flag.save')}
          </Button>
        ) : (
          <Button
            color={ACTION_COLORS.positive}
            disabled={disabled}
            w={{ base: '100%', xs: 'auto' }}
            onClick={() => setFlagCreateModalOpen(true)}
          >
            {t('admin.button.challenges.flag.add.normal')}
          </Button>
        )}
      </Group>
      <Divider />
      {challenge?.type === ChallengeType.DynamicContainer ? (
        <Stack>
          <TextInput
            label={t('admin.content.games.challenges.flag.template')}
            size="sm"
            value={flagTemplate}
            placeholder="flag{[GUID]}"
            onChange={(e) => setFlagTemplate(e.target.value)}
            classNames={{ input: misc.ffmono }}
          />
          <Stack gap={2} pb={8}>
            <Text size="md" fw="bold">
              {t('admin.content.games.challenges.flag.instructions.description')}
            </Text>
            <List size="sm" spacing={2}>
              <List.Item>
                <Trans i18nKey="admin.content.games.challenges.flag.instructions.guid">
                  _<Code>_</Code>_
                </Trans>
              </List.Item>
              <List.Item>
                <Trans i18nKey="admin.content.games.challenges.flag.instructions.team_hash">
                  _<Code>_</Code>_
                </Trans>
              </List.Item>
              <List.Item>
                <Trans i18nKey="admin.content.games.challenges.flag.instructions.leet">
                  _<Code>_</Code>_
                </Trans>
              </List.Item>
              <List.Item>
                <Trans i18nKey="admin.content.games.challenges.flag.instructions.both">
                  _<Code>_</Code>
                  <Code>_</Code>_
                </Trans>
              </List.Item>
              <List.Item>
                <Trans i18nKey="admin.content.games.challenges.flag.instructions.complex">
                  _<Code>_</Code>
                  <Code>_</Code>_
                </Trans>
              </List.Item>
            </List>
            <Text size="md" fw="bold">
              {t('admin.content.games.challenges.flag.instructions.example')}
            </Text>
            <List size="sm" spacing={2}>
              <List.Item>
                {t('admin.content.games.challenges.flag.instructions.leave_empty')}
                {willGenerate}
                <WrappingCode>{`flag{1bab71b8-117f-4dea-a047-340b72101d7b}`}</WrappingCode>
              </List.Item>
              <List.Item>
                <WrappingCode>{`flag{hello world}`}</WrappingCode>
                {willGenerate}
                <WrappingCode>{`flag{He1lo_w0r1d}`}</WrappingCode>
              </List.Item>
              <List.Item>
                <WrappingCode>{`[CLEET]flag{hello sara}`}</WrappingCode>
                {willGenerate}
                <WrappingCode>{`flag{He1!o_$@rA}`}</WrappingCode>
              </List.Item>
              <List.Item>
                <WrappingCode>{`flag{hello_world_[TEAM_HASH]}`}</WrappingCode>
                {willGenerate}
                <WrappingCode>{`flag{hello_world_5418ce4d815c}`}</WrappingCode>
              </List.Item>
              <List.Item>
                <WrappingCode>{`[LEET]flag{hello world [TEAM_HASH]}`}</WrappingCode>
                {willGenerate}
                <WrappingCode>{`flag{He1lo_w0r1d_5418ce4d815c}`}</WrappingCode>
              </List.Item>
            </List>
          </Stack>
        </Stack>
      ) : (
        <PagedFlagEditor onDelete={onDelete} refreshToken={refreshToken} unifiedAttachment={challenge?.attachment} />
      )}
      <FlagCreateModal
        title={t('admin.button.challenges.flag.add.normal')}
        size="min(32rem, calc(100vw - 2rem))"
        opened={flagCreateModalOpen}
        onClose={() => {
          setFlagCreateModalOpen(false)
          onFlagsChanged()
        }}
      />
    </Stack>
  )
}

const FlagsWithAttachments: FC<FlagEditProps> = ({ onDelete, onFlagsChanged, refreshToken }) => {
  const [attachmentUploadModalOpened, setAttachmentUploadModalOpened] = useState(false)
  const [remoteAttachmentModalOpened, setRemoteAttachmentModalOpened] = useState(false)

  const { t } = useTranslation()

  return (
    <Stack>
      <Group justify="space-between" wrap="wrap" mt="md">
        <Title order={2}>{t('admin.content.games.challenges.flag.title')}</Title>
        <Group justify="right" wrap="wrap" w={{ base: '100%', sm: 'auto' }}>
          <Button
            w={{ base: '100%', sm: 'auto' }}
            variant="default"
            onClick={() => setRemoteAttachmentModalOpened(true)}
          >
            {t('admin.button.challenges.flag.add.remote')}
          </Button>
          <Button
            color={ACTION_COLORS.positive}
            w={{ base: '100%', sm: 'auto' }}
            onClick={() => setAttachmentUploadModalOpened(true)}
          >
            {t('admin.button.challenges.flag.add.dynamic')}
          </Button>
        </Group>
      </Group>
      <Divider />
      <PagedFlagEditor onDelete={onDelete} refreshToken={refreshToken} />
      <AttachmentUploadModal
        title={t('admin.button.challenges.flag.add.dynamic')}
        size="min(44rem, calc(100vw - 2rem))"
        opened={attachmentUploadModalOpened}
        onClose={() => {
          setAttachmentUploadModalOpened(false)
          onFlagsChanged()
        }}
      />
      <AttachmentRemoteEditModal
        title={t('admin.button.challenges.flag.add.remote')}
        size="min(44rem, calc(100vw - 2rem))"
        opened={remoteAttachmentModalOpened}
        onClose={() => {
          setRemoteAttachmentModalOpened(false)
          onFlagsChanged()
        }}
      />
    </Stack>
  )
}

const GameChallengeEdit: FC = () => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]
  const modals = useModals()
  const { classes } = useDisplayInputStyles({ fw: 'bold', ff: 'monospace' })
  const { challenge, mutate } = useEditChallenge(numId, numCId)
  const [flagListRefreshToken, setFlagListRefreshToken] = useState(0)

  const { t } = useTranslation()

  const onDeleteFlag = (flag: FlagInfoModel) => {
    modals.openConfirmModal({
      ...confirmationProps(t, t('admin.button.challenges.flag.delete')),
      size: 'min(35rem, calc(100vw - 2rem))',
      children: (
        <Stack>
          <Text>{t('admin.content.games.challenges.flag.delete')}</Text>
          <Input variant="unstyled" value={flag.flag} w="100%" size="md" readOnly classNames={classes} />
        </Stack>
      ),
      onConfirm: () => flag.id && onConfirmDeleteFlag(flag.id),
      confirmProps: { color: 'red' },
    })
  }

  const onConfirmDeleteFlag = async (id: number) => {
    try {
      await api.edit.editRemoveFlag(numId, numCId, id)
      showNotification({
        color: 'teal',
        message: t('admin.notification.games.challenges.flag.deleted'),
        icon: <Icon path={mdiCheck} size={1} />,
      })
      if (challenge) {
        mutate({
          ...challenge,
          flags: challenge.flags.filter((f) => f.id !== id),
        })
      }
      setFlagListRefreshToken((current) => current + 1)
    } catch (e) {
      showErrorMsg(e, t)
    }
  }

  return (
    <WithChallengeEdit
      isLoading={!challenge}
      headProps={{ justify: 'space-between' }}
      backUrl={`/admin/games/${id}/challenges`}
      head={
        <>
          <Title order={2} size="h3" className={misc.wordBreakAll}>
            {challenge?.title}
          </Title>
          <Group wrap="wrap" justify="right" w={{ base: '100%', sm: 'auto' }}>
            <Button
              w={{ base: '100%', sm: 'auto' }}
              component={Link}
              variant="default"
              leftSection={<Icon path={mdiPuzzleEditOutline} size={1} />}
              to={`/admin/games/${id}/challenges/${numCId}`}
            >
              {t('admin.button.challenges.edit')}
            </Button>
          </Group>
        </>
      }
    >
      {challenge &&
      (challenge.type === ChallengeType.AttackDefense || challenge.type === ChallengeType.KingOfTheHill) ? (
        <AdEngineAttachment />
      ) : challenge && challenge.type === ChallengeType.DynamicAttachment ? (
        <FlagsWithAttachments
          onDelete={onDeleteFlag}
          onFlagsChanged={() => setFlagListRefreshToken((current) => current + 1)}
          refreshToken={flagListRefreshToken}
        />
      ) : (
        <OneAttachmentWithFlags
          onDelete={onDeleteFlag}
          onFlagsChanged={() => setFlagListRefreshToken((current) => current + 1)}
          refreshToken={flagListRefreshToken}
        />
      )}
    </WithChallengeEdit>
  )
}

export default GameChallengeEdit
