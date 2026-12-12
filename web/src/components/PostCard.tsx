import { ActionIcon, Anchor, Avatar, Card, Group, Skeleton, Stack, Text, Title, Tooltip } from '@mantine/core'
import { mdiArrowRight, mdiPencilOutline, mdiPinOffOutline, mdiPinOutline } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Markdown } from '@Components/MarkdownRenderer'
import { RequireRole } from '@Components/WithRole'
import { useLanguage } from '@Utils/I18n'
import { useUserRole } from '@Hooks/useUser'
import { PostInfoModel, Role } from '@Api'
import classes from '@Styles/PostCard.module.css'

export interface PostCardProps {
  post: PostInfoModel
  headingOrder?: 2 | 3
  layout?: 'card' | 'feed'
  onTogglePinned?: (post: PostInfoModel, setDisabled: (value: boolean) => void) => void
}

export const PostFeedSkeleton: FC = () => {
  const { t } = useTranslation()
  return (
    <Stack gap={0} role="status" aria-label={t('post.content.loading', 'Loading posts')} data-posts-loading>
      {[0, 1, 2].map((index) => (
        <div key={index} className={classes.card} data-layout="feed" aria-hidden="true">
          <div className={classes.content}>
            <div className={classes.byline}>
              <Skeleton circle height={32} animate={false} />
              <Skeleton height={12} width="34%" animate={false} />
            </div>
            <Skeleton height={20} width="68%" my="sm" animate={false} />
            <Skeleton height={14} width="85%" animate={false} />
            <Group justify="space-between" className={classes.footer} mih="var(--app-touch-target)">
              <Skeleton height={12} width="28%" animate={false} />
              <Skeleton height={12} width="20%" animate={false} />
            </Group>
          </div>
        </div>
      ))}
    </Stack>
  )
}

export const PostCard: FC<PostCardProps> = ({ post, onTogglePinned, headingOrder = 2, layout = 'card' }) => {
  const { role } = useUserRole()
  const { t } = useTranslation()
  const [disabled, setDisabled] = useState(false)

  const { locale } = useLanguage()
  const author = post.authorName ?? t('common.content.anonymous', 'Anonymous')
  const published = dayjs(post.time).locale(locale)

  const pinLabel = post.isPinned ? t('post.button.unpin', 'Unpin post') : t('post.button.pin', 'Pin post')
  const editLabel = t('post.button.edit', 'Edit post')

  return (
    <Card
      component="article"
      p={0}
      className={classes.card}
      data-post-card={post.id}
      data-layout={layout}
      data-pinned={post.isPinned || undefined}
    >
      <div className={classes.content}>
        <header className={classes.byline}>
          <Avatar imageProps={{ loading: 'lazy' }} alt="" src={post.authorAvatar} size={32} aria-hidden="true">
            {author.slice(0, 1)}
          </Avatar>
          <div className={classes.author}>
            <Text component="span" size="sm" fw={600} className={classes.authorName}>
              {author}
            </Text>
            <Text
              component="time"
              dateTime={published.isValid() ? published.toISOString() : undefined}
              title={published.isValid() ? published.format('LLL') : undefined}
              className={classes.date}
            >
              {published.isValid()
                ? published.format('LL')
                : t('post.content.date_unavailable', 'Publication date unavailable')}
            </Text>
          </div>
          {post.isPinned && (
            <span className={classes.pinned}>
              <Icon path={mdiPinOutline} size={0.68} aria-hidden="true" />
              {t('post.content.pinned_label', 'Pinned')}
            </span>
          )}
        </header>

        <Title order={headingOrder} className={classes.title}>
          <Link to={`/posts/${post.id}`} className={classes.titleLink}>
            {post.title}
          </Link>
        </Title>

        {post.summary.trim() && (
          <div className={classes.summary}>
            <Markdown source={post.summary} />
          </div>
        )}

        <footer className={classes.footer}>
          {!!post.tags?.length && (
            <Group gap="xs" className={classes.tags}>
              {post.tags.map((tag, idx) => (
                <span key={`${tag}-${idx}`}>#{tag}</span>
              ))}
            </Group>
          )}
          <Group gap="xs" className={classes.actions}>
            <Anchor
              component={Link}
              to={`/posts/${post.id}`}
              fw={600}
              size="sm"
              className={classes.details}
              aria-label={`${t('post.content.read_post', 'Read post')} — ${post.title}`}
            >
              {t('post.content.read_post', 'Read post')}
              <Icon path={mdiArrowRight} size={0.75} aria-hidden="true" />
            </Anchor>
            {RequireRole(Role.Admin, role) && (
              <Group gap={4} wrap="nowrap" className={classes.adminActions}>
                {onTogglePinned && (
                  <Tooltip label={pinLabel}>
                    <ActionIcon
                      variant="subtle"
                      type="button"
                      loading={disabled}
                      disabled={disabled}
                      aria-label={`${pinLabel} — ${post.title}`}
                      onClick={() => onTogglePinned(post, setDisabled)}
                    >
                      <Icon path={post.isPinned ? mdiPinOffOutline : mdiPinOutline} size={0.85} aria-hidden="true" />
                    </ActionIcon>
                  </Tooltip>
                )}
                <Tooltip label={editLabel}>
                  <ActionIcon
                    component={Link}
                    variant="subtle"
                    to={`/posts/${post.id}/edit`}
                    aria-label={`${editLabel} — ${post.title}`}
                  >
                    <Icon path={mdiPencilOutline} size={0.85} aria-hidden="true" />
                  </ActionIcon>
                </Tooltip>
              </Group>
            )}
          </Group>
        </footer>
      </div>
    </Card>
  )
}
