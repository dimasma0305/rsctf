import { Button, Group, SimpleGrid, Stack, TagsInput, Text, Textarea, TextInput, Title } from '@mantine/core'
import { useModals } from '@mantine/modals'
import { showNotification } from '@mantine/notifications'
import { mdiCheck, mdiContentSaveOutline, mdiDeleteOutline, mdiFileCheckOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useParams } from 'react-router'
import { useSWRConfig } from 'swr'
import { confirmationProps } from '@Components/ui/confirmationProps'
import { WithNavBar } from '@Components/WithNavbar'
import { WithRole } from '@Components/WithRole'
import { invalidatePostPageCaches } from '@Utils/PostFeed'
import { RetryableMutationOwner } from '@Utils/RetryableMutationOwner'
import { showErrorMsg } from '@Utils/Shared'
import { useIsMobile } from '@Utils/ThemeOverride'
import api, { PostEditModel, Role } from '@Api'

const PostEdit: FC = () => {
  const { postId } = useParams()
  const navigate = useNavigate()
  const { mutate: mutateCache } = useSWRConfig()

  const { t } = useTranslation()

  useEffect(() => {
    if (postId?.length !== 8 && postId !== 'new') {
      navigate('/404')
      return
    }
  }, [postId, navigate])

  const { data: curPost } = api.info.useInfoGetPost(
    postId ?? '',
    {
      refreshInterval: 0,
      revalidateOnFocus: false,
      shouldRetryOnError: false,
    },
    postId?.length === 8
  )

  const [post, setPost] = useState<PostEditModel>({
    title: curPost?.title ?? '',
    content: curPost?.content ?? '',
    summary: curPost?.summary ?? '',
    tags: curPost?.tags ?? [],
  })

  const [tags, setTags] = useState<string[]>([])
  const [disabled, setDisabled] = useState(false)
  const [hasChanged, setHasChanged] = useState(false)
  const createOwner = useRef(new RetryableMutationOwner())
  const saveInFlight = useRef(false)

  const modals = useModals()

  const isMobile = useIsMobile()

  useEffect(() => {
    createOwner.current.cancel()
    saveInFlight.current = false
    setDisabled(false)
    return () => createOwner.current.cancel()
  }, [postId])

  const publishPostCaches = async () => {
    await Promise.all([
      api.info.mutateInfoGetLatestPosts(),
      api.info.mutateInfoGetPosts(),
      invalidatePostPageCaches(mutateCache),
    ])
  }

  const onUpdate = async (): Promise<boolean> => {
    if (postId === 'new') {
      const digest = JSON.stringify({
        title: post.title ?? '',
        summary: post.summary ?? '',
        content: post.content ?? '',
        tags: post.tags ?? [],
        isPinned: post.isPinned ?? false,
      })
      const lease = createOwner.current.claim(digest)
      if (!lease) return false
      setDisabled(true)

      try {
        const res = await api.edit.editAddPost(post, lease.operationId, { signal: lease.signal })
        await publishPostCaches()
        if (!createOwner.current.settle(lease, true)) return false
        showNotification({
          color: 'teal',
          message: t('post.notification.created'),
          icon: <Icon path={mdiCheck} size={24} />,
        })
        setHasChanged(false)
        navigate(`/posts/${res.data}/edit`)
        return true
      } catch (e) {
        if (!createOwner.current.settle(lease, false)) return false
        showErrorMsg(e, t)
        setDisabled(false)
        return false
      }
    } else if (postId?.length === 8) {
      if (saveInFlight.current) return false
      saveInFlight.current = true
      setDisabled(true)

      try {
        // Temporary workaround for an issue where posts could not be updated.
        // Ideally, the pin/unpin functionality should be handled by a separate API endpoint.
        const { isPinned: _, ...postWithoutPin } = post

        const res = await api.edit.editUpdatePost(postId, postWithoutPin)
        api.info.mutateInfoGetPost(postId, res.data)
        await publishPostCaches()
        showNotification({
          color: 'teal',
          message: t('post.notification.saved'),
          icon: <Icon path={mdiCheck} size={24} />,
        })
        setHasChanged(false)
        return true
      } catch (e) {
        showErrorMsg(e, t)
        return false
      } finally {
        saveInFlight.current = false
        setDisabled(false)
      }
    }
    return false
  }

  const onDelete = async () => {
    if (!postId) return
    setDisabled(true)

    try {
      await api.edit.editDeletePost(postId)
      api.info.mutateInfoGetPosts()
      api.info.mutateInfoGetLatestPosts()
      void invalidatePostPageCaches(mutateCache)
      navigate('/posts')
    } catch (e) {
      showErrorMsg(e, t)
    } finally {
      setDisabled(false)
    }
  }

  useEffect(() => {
    if (!curPost) return

    setPost({
      title: curPost.title,
      content: curPost.content,
      summary: curPost.summary,
      isPinned: curPost.isPinned,
      tags: curPost.tags ?? [],
    })
    setTags(curPost.tags ?? [])
  }, [curPost])

  useEffect(() => {
    if (!curPost) return
    setHasChanged(
      post.title !== curPost.title ||
        post.content !== curPost.content ||
        post.summary !== curPost.summary ||
        post.isPinned !== curPost.isPinned ||
        (post.tags?.some((tag) => !curPost?.tags?.includes(tag)) ?? false)
    )
  }, [post, curPost])

  const titlePart = (
    <>
      <TextInput
        label={t('post.label.title')}
        value={post.title ?? ''}
        disabled={disabled}
        onChange={(e) => setPost({ ...post, title: e.currentTarget.value })}
      />
      <TagsInput
        label={t('post.label.tag')}
        data={tags.map((o) => ({ value: o, label: o })) || []}
        placeholder={t('post.label.add_tag')}
        value={post?.tags ?? []}
        onChange={(values) => setPost({ ...post, tags: values })}
        styles={{ inputField: { minHeight: 28 } }}
        clearable
        disabled={disabled}
      />
    </>
  )

  return (
    <WithNavBar withHeader stickyHeader>
      <WithRole requiredRole={Role.Admin}>
        <Stack mt={isMobile ? 25 : 30}>
          <Group justify="space-between" align="center" wrap="wrap">
            <Title order={1} size="h2">
              {postId === 'new' ? t('post.button.new') : t('post.button.edit')}
            </Title>
            <Group justify="right">
              {postId?.length === 8 && (
                <>
                  <Button
                    disabled={disabled}
                    color="red"
                    leftSection={<Icon path={mdiDeleteOutline} size={1} />}
                    variant="subtle"
                    onClick={() =>
                      modals.openConfirmModal({
                        ...confirmationProps(t, t('post.button.delete')),
                        children: (
                          <Text size="sm">
                            {t('post.content.delete', {
                              title: curPost?.title,
                            })}
                          </Text>
                        ),
                        onConfirm: onDelete,
                        confirmProps: { color: 'red' },
                      })
                    }
                  >
                    {t('post.button.delete')}
                  </Button>
                  <Button
                    disabled={disabled}
                    variant="default"
                    leftSection={<Icon path={mdiFileCheckOutline} size={1} />}
                    onClick={() => {
                      if (hasChanged) {
                        modals.openConfirmModal({
                          ...confirmationProps(t, t('post.button.save')),
                          title: t('post.content.updated.title'),
                          children: <Text size="sm">{t('post.content.updated.content')}</Text>,
                          onConfirm: async () => {
                            if (await onUpdate()) navigate(`/posts/${postId}`)
                          },
                        })
                      } else {
                        navigate(`/posts/${postId}`)
                      }
                    }}
                  >
                    {t('post.button.goto')}
                  </Button>
                </>
              )}
              <Button
                disabled={disabled}
                leftSection={<Icon path={mdiContentSaveOutline} size={1} />}
                onClick={() => void onUpdate()}
              >
                {postId === 'new' ? t('post.button.new') : t('post.button.save')}
              </Button>
            </Group>
          </Group>
          {isMobile ? titlePart : <SimpleGrid cols={2}>{titlePart}</SimpleGrid>}
          <Textarea
            label={
              <Group gap="sm">
                <Text size="sm">{t('post.label.summary')}</Text>
                <Text size="xs" c="dimmed">
                  {t('admin.content.markdown_support')}
                </Text>
              </Group>
            }
            autosize
            disabled={disabled}
            value={post.summary ?? ''}
            onChange={(e) => setPost({ ...post, summary: e.currentTarget.value })}
            minRows={5}
            maxRows={5}
          />
          <Textarea
            label={
              <Group gap="sm">
                <Text size="sm">{t('post.label.content')}</Text>
                <Text size="xs" c="dimmed">
                  {t('admin.content.markdown_support')}
                </Text>
              </Group>
            }
            autosize
            disabled={disabled}
            value={post.content ?? ''}
            onChange={(e) => setPost({ ...post, content: e.currentTarget.value })}
            minRows={isMobile ? 14 : 16}
            maxRows={isMobile ? 14 : 16}
          />
        </Stack>
      </WithRole>
    </WithNavBar>
  )
}

export default PostEdit
