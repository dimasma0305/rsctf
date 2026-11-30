import {
  Button,
  Center,
  Chip,
  Code,
  Divider,
  FileButton,
  Group,
  Input,
  List,
  Overlay,
  Pagination,
  Progress,
  ScrollArea,
  Stack,
  Text,
  TextInput,
  Title,
  alpha,
  useMantineColorScheme,
  useMantineTheme,
} from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiPuzzleEditOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, PropsWithChildren, useEffect, useRef, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'
import { AttachmentRemoteEditModal } from '@Components/admin/AttachmentRemoteEditModal'
import { AttachmentUploadModal } from '@Components/admin/AttachmentUploadModal'
import { FlagCreateModal } from '@Components/admin/FlagCreateModal'
import { FlagEditPanel } from '@Components/admin/FlagEditPanel'
import { WithChallengeEdit } from '@Components/admin/WithChallengeEdit'
import { StatusAlert } from '@Components/ui/StatusAlert'
import { challengeRevision, ChallengeMutationOperation, prepareChallengeMutation } from '@Utils/ChallengeMutation'
import { showErrorMsg } from '@Utils/Shared'
import { useDisplayInputStyles } from '@Utils/ThemeOverride'
import { useEditChallenge } from '@Hooks/useEdit'
import api, { Attachment, ChallengeType, FileType, FlagInfoModel, FlagPageModel } from '@Api'
import misc from '@Styles/Misc.module.css'
import uploadClasses from '@Styles/Upload.module.css'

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
  const { colorScheme } = useMantineColorScheme()
  const { t } = useTranslation()

  useEffect(() => {
    const controller = new AbortController()
    void api.edit
      .editGetFlags(
        numId,
        numCId,
        { offset: (page - 1) * FLAG_PAGE_SIZE, limit: FLAG_PAGE_SIZE },
        { signal: controller.signal }
      )
      .then((response) => setResult(response.data))
      .catch((error) => {
        if (!controller.signal.aborted) showErrorMsg(error, t)
      })
    return () => controller.abort()
  }, [numCId, numId, page, refreshToken, t])

  const flags = result?.items ?? challenge?.flags ?? []
  const pageCount = Math.max(1, Math.ceil((result?.total ?? flags.length) / FLAG_PAGE_SIZE))

  useEffect(() => {
    if (page > pageCount) setPage(pageCount)
  }, [page, pageCount])

  return (
    <Stack gap="sm">
      {!!result?.violationCount && (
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
      <ScrollArea h="clamp(18rem, calc(100dvh - 32rem), 52rem)" pos="relative">
        {!flags.length && (
          <>
            <Overlay opacity={0.3} color={colorScheme === 'dark' ? 'black' : 'white'} />
            <Center mih="18rem">
              <Stack gap={0}>
                <Title order={2}>{t('admin.content.games.challenges.flag.empty.title')}</Title>
                <Text>{t('admin.content.games.challenges.flag.empty.description')}</Text>
              </Stack>
            </Center>
          </>
        )}
        <FlagEditPanel flags={flags} onDelete={onDelete} unifiedAttachment={unifiedAttachment} />
      </ScrollArea>
      {pageCount > 1 && (
        <Pagination value={page} onChange={setPage} total={pageCount} aria-label="Flag pages" withEdges />
      )}
    </Stack>
  )
}

const WrappingCode: FC<PropsWithChildren> = ({ children }) => (
  <Code style={{ overflowWrap: 'anywhere', whiteSpace: 'normal' }}>{children}</Code>
)

// Single-attachment editor (upload local / set remote / clear), shared by the
// standard one-attachment challenges and the A&D/KotH path (which has no flag
// editor of its own — flags are engine-managed — but can still ship a file).
const AttachmentEditor: FC = () => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]

  const { challenge, mutate } = useEditChallenge(numId, numCId)

  const [disabled, setDisabled] = useState(false)
  const [type, setType] = useState<FileType>(challenge?.attachment?.type ?? FileType.None)
  const [remoteUrl, setRemoteUrl] = useState(challenge?.attachment?.url ?? '')
  const [progress, setProgress] = useState(0)
  const uploadOperationRef = useRef<{ fileKey: string; id: string } | null>(null)

  const modals = useModals()
  const theme = useMantineTheme()
  const { t } = useTranslation()

  useEffect(() => {
    if (challenge) {
      setType(challenge.attachment?.type ?? FileType.None)
      setRemoteUrl(challenge.attachment?.url ?? '')
    }
  }, [challenge])

  const FileTypeDesrcMap = new Map<FileType, string>([
    [FileType.None, t('challenge.file_type.none')],
    [FileType.Remote, t('challenge.file_type.remote')],
    [FileType.Local, t('challenge.file_type.local')],
  ])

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
        uploadOperationRef.current = { fileKey, id: crypto.randomUUID() }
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
        setProgress(0)
        setDisabled(false)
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
    <Stack>
      <Group justify="space-between" wrap="wrap" mt="md">
        <Title order={2}>{t('admin.content.games.challenges.attachment.title')}</Title>
        {type !== FileType.Remote ? (
          <FileButton onChange={onUpload}>
            {(props) => (
              <Button
                {...props}
                fullWidth
                className={uploadClasses.button}
                disabled={type !== FileType.Local}
                w={{ base: '100%', xs: '122px' }}
                color={progress !== 0 ? 'cyan' : theme.primaryColor}
              >
                <div className={uploadClasses.label}>
                  {progress !== 0
                    ? t('admin.button.challenges.attachment.uploading')
                    : t('admin.button.challenges.attachment.upload')}
                </div>
                {progress !== 0 && (
                  <Progress
                    value={progress}
                    className={uploadClasses.progress}
                    color={alpha(theme.colors[theme.primaryColor][2], 0.35)}
                    radius="sm"
                  />
                )}
              </Button>
            )}
          </FileButton>
        ) : (
          <Button
            disabled={disabled || !/^https?:\/\//i.test(remoteUrl.trim())}
            w={{ base: '100%', xs: '122px' }}
            onClick={onRemote}
          >
            {t('admin.button.challenges.attachment.save_url')}
          </Button>
        )}
      </Group>
      <Divider />
      <Group justify="space-between" align="flex-end" wrap="wrap">
        <Input.Wrapper
          label={t('admin.content.games.challenges.attachment.type')}
          required
          style={{ flex: '1 1 18rem', minWidth: 0 }}
        >
          <Chip.Group
            value={type}
            onChange={(e) => {
              if (e === FileType.None) {
                modals.openConfirmModal({
                  title: t('admin.content.games.challenges.attachment.clear.title'),
                  children: <Text size="sm">{t('admin.content.games.challenges.attachment.clear.description')}</Text>,
                  onConfirm: onConfirmClear,
                  confirmProps: { color: 'orange' },
                })
              } else {
                setType(e as FileType)
              }
            }}
          >
            <Group justify="left" gap="sm" mih="2.25rem" wrap="wrap">
              {Object.entries(FileType).map((ft) => (
                <Chip key={ft[0]} value={ft[1]} size="sm">
                  {FileTypeDesrcMap.get(ft[1])}
                </Chip>
              ))}
            </Group>
          </Chip.Group>
        </Input.Wrapper>
        {type !== FileType.Remote ? (
          <TextInput
            label={t('admin.content.games.challenges.attachment.link')}
            readOnly
            disabled={disabled || type === FileType.None}
            value={challenge?.attachment?.url ?? ''}
            style={{ flex: '2 1 24rem', minWidth: 0 }}
            classNames={{ input: uploadClasses.hover }}
            onClick={() =>
              challenge?.attachment?.url && window.open(challenge.attachment.url, '_blank', 'noopener,noreferrer')
            }
          />
        ) : (
          <TextInput
            label={t('admin.content.games.challenges.attachment.link')}
            disabled={disabled}
            value={remoteUrl}
            style={{ flex: '2 1 24rem', minWidth: 0 }}
            classNames={{ input: uploadClasses.hover }}
            onChange={(e) => setRemoteUrl(e.target.value)}
          />
        )}
      </Group>
    </Stack>
  )
}

// A&D / KotH: flags are engine-managed, but the challenge can still ship a
// downloadable attachment (e.g. the service source to attack + patch).
const AdEngineAttachment: FC = () => {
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
      <AttachmentEditor />
    </Stack>
  )
}

// with only one attachment
const OneAttachmentWithFlags: FC<FlagEditProps> = ({ onDelete, onFlagsChanged, refreshToken }) => {
  const { id, chalId } = useParams()
  const [numId, numCId] = [parseInt(id ?? '-1'), parseInt(chalId ?? '-1')]

  const { challenge, mutate } = useEditChallenge(numId, numCId)

  const [disabled, setDisabled] = useState(false)
  const [type, setType] = useState<FileType>(challenge?.attachment?.type ?? FileType.None)
  const [remoteUrl, setRemoteUrl] = useState(challenge?.attachment?.url ?? '')
  const [flagTemplate, setFlagTemplate] = useState(challenge?.flagTemplate ?? '')
  const flagTemplateOperation = useRef<ChallengeMutationOperation | null>(null)

  const modals = useModals()
  const { t } = useTranslation()

  useEffect(() => {
    if (challenge) {
      setType(challenge.attachment?.type ?? FileType.None)
      setRemoteUrl(challenge.attachment?.url ?? '')
      setFlagTemplate(challenge.flagTemplate ?? '')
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
      if (challenge) {
        mutate({
          ...challenge,
          attachment: null,
        })
      }
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  const theme = useMantineTheme()
  const [progress, setProgress] = useState(0)
  const [flagCreateModalOpen, setFlagCreateModalOpen] = useState(false)
  const uploadOperationRef = useRef<{ fileKey: string; id: string } | null>(null)
  const FileTypeDesrcMap = new Map<FileType, string>([
    [FileType.None, t('challenge.file_type.none')],
    [FileType.Remote, t('challenge.file_type.remote')],
    [FileType.Local, t('challenge.file_type.local')],
  ])

  const onUpload = async (file: File | null) => {
    if (!file) return

    setProgress(0)
    setDisabled(true)

    try {
      const fileKey = `${file.name}:${file.size}:${file.lastModified}`
      if (uploadOperationRef.current?.fileKey !== fileKey) {
        uploadOperationRef.current = { fileKey, id: crypto.randomUUID() }
      }
      const res = await api.assets.assetsUpload(
        {
          files: [file],
        },
        { operationId: uploadOperationRef.current.id },
        {
          onUploadProgress: (e) => {
            setProgress((e.loaded / (e.total ?? 1)) * 90)
          },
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
        setProgress(0)
        setDisabled(false)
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
      <Group justify="space-between" wrap="wrap" mt="md">
        <Title order={2}>{t('admin.content.games.challenges.attachment.title')}</Title>
        {type !== FileType.Remote ? (
          <FileButton onChange={onUpload}>
            {(props) => (
              <Button
                {...props}
                fullWidth
                className={uploadClasses.button}
                disabled={type !== FileType.Local}
                w={{ base: '100%', xs: '122px' }}
                color={progress !== 0 ? 'cyan' : theme.primaryColor}
              >
                <div className={uploadClasses.label}>
                  {progress !== 0
                    ? t('admin.button.challenges.attachment.uploading')
                    : t('admin.button.challenges.attachment.upload')}
                </div>
                {progress !== 0 && (
                  <Progress
                    value={progress}
                    className={uploadClasses.progress}
                    color={alpha(theme.colors[theme.primaryColor][2], 0.35)}
                    radius="sm"
                  />
                )}
              </Button>
            )}
          </FileButton>
        ) : (
          <Button
            disabled={disabled || !/^https?:\/\//i.test(remoteUrl.trim())}
            w={{ base: '100%', xs: '122px' }}
            onClick={onRemote}
          >
            {t('admin.button.challenges.attachment.save_url')}
          </Button>
        )}
      </Group>
      <Divider />
      <Group justify="space-between" align="flex-end" wrap="wrap">
        <Input.Wrapper
          label={t('admin.content.games.challenges.attachment.type')}
          required
          style={{ flex: '1 1 18rem', minWidth: 0 }}
        >
          <Chip.Group
            value={type}
            onChange={(e) => {
              if (e === FileType.None) {
                modals.openConfirmModal({
                  title: t('admin.content.games.challenges.attachment.clear.title'),
                  children: <Text size="sm">{t('admin.content.games.challenges.attachment.clear.description')}</Text>,
                  onConfirm: onConfirmClear,
                  confirmProps: { color: 'orange' },
                })
              } else {
                setType(e as FileType)
              }
            }}
          >
            <Group justify="left" gap="sm" mih="2.25rem" wrap="wrap">
              {Object.entries(FileType).map((type) => (
                <Chip key={type[0]} value={type[1]} size="sm">
                  {FileTypeDesrcMap.get(type[1])}
                </Chip>
              ))}
            </Group>
          </Chip.Group>
        </Input.Wrapper>
        {type !== FileType.Remote ? (
          <TextInput
            label={t('admin.content.games.challenges.attachment.link')}
            readOnly
            disabled={disabled || type === FileType.None}
            value={challenge?.attachment?.url ?? ''}
            style={{ flex: '2 1 24rem', minWidth: 0 }}
            classNames={{ input: uploadClasses.hover }}
            onClick={() =>
              challenge?.attachment?.url && window.open(challenge.attachment.url, '_blank', 'noopener,noreferrer')
            }
          />
        ) : (
          <TextInput
            label={t('admin.content.games.challenges.attachment.link')}
            disabled={disabled}
            value={remoteUrl}
            style={{ flex: '2 1 24rem', minWidth: 0 }}
            classNames={{ input: uploadClasses.hover }}
            onChange={(e) => setRemoteUrl(e.target.value)}
          />
        )}
      </Group>
      <Group justify="space-between" wrap="wrap" mt="md">
        <Title order={2}>{t('admin.content.games.challenges.flag.title')}</Title>
        {challenge?.type === ChallengeType.DynamicContainer ? (
          <Button w={{ base: '100%', xs: 'auto' }} disabled={disabled} onClick={onChangeFlagTemplate}>
            {t('admin.button.challenges.flag.save')}
          </Button>
        ) : (
          <Button disabled={disabled} w={{ base: '100%', xs: '122px' }} onClick={() => setFlagCreateModalOpen(true)}>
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
          <Button w={{ base: '100%', sm: 'auto' }} onClick={() => setAttachmentUploadModalOpened(true)}>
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
      title: t('admin.button.challenges.flag.delete'),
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
          <Title order={2} className={misc.wordBreakAll}>
            # {challenge?.title}
          </Title>
          <Group wrap="wrap" justify="right" w={{ base: '100%', sm: 'auto' }}>
            <Button
              w={{ base: '100%', sm: 'auto' }}
              component={Link}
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
