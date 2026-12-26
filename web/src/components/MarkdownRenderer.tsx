import { Skeleton, Text, TextProps, Typography } from '@mantine/core'
import 'katex/dist/katex.min.css'
import { Marked } from 'marked'
import { forwardRef, memo, useMemo, Suspense, FC } from 'react'
import { HeadingBase, HeadingBaseExtension } from '@Utils/marked/HeadingBaseExtension'
import { KatexExtension } from '@Utils/marked/KatexExtension'
import { ShikiExtension } from '@Utils/marked/ShikiExtension'
import { sanitizeMarkdownDocumentHtml, sanitizeMarkdownHtml } from '@Utils/sanitize'
import classes from '@Styles/Typography.module.css'

export interface MarkdownProps extends React.ComponentPropsWithoutRef<'div'> {
  source: string
  /** Highest heading level the document may use, so it nests under the page's own headings. */
  headingBase?: HeadingBase
}

interface InlineMarkdownProps extends TextProps {
  source: string
}

export const InlineMarkdown = forwardRef<HTMLParagraphElement, InlineMarkdownProps>((props, ref) => {
  const { source, ...others } = props

  const inlineMarked = useMemo(() => {
    const instance = new Marked()
    instance.use(KatexExtension()).setOptions({ silent: true })
    return instance
  }, [])

  return (
    <Text
      ref={ref}
      {...others}
      className={classes.inline}
      dangerouslySetInnerHTML={{
        __html: sanitizeMarkdownHtml((inlineMarked.parseInline(source) as string) ?? ''),
      }}
    />
  )
})

export const ContentPlaceholder: FC = () => (
  <>
    <Skeleton height={14} mt={8} radius="xl" />
    <Skeleton height={14} mt={8} radius="xl" />
    <Skeleton height={14} mt={8} width="60%" radius="xl" />
    <Skeleton height={14} mt={8 + 14} radius="xl" />
    <Skeleton height={14} mt={8} radius="xl" />
    <Skeleton height={14} mt={8} width="30%" radius="xl" />
    <Skeleton height={14} mt={8 + 14} radius="xl" />
    <Skeleton height={14} mt={8} width="80%" radius="xl" />
  </>
)

const MarkdownRenderer: FC<Pick<MarkdownProps, 'source' | 'headingBase'>> = memo(function MarkdownRenderer({
  source,
  headingBase,
}) {
  const marked = useMemo(() => {
    const instance = new Marked()
    instance.use(KatexExtension()).use(ShikiExtension()).setOptions({ silent: true })
    if (headingBase) instance.use(HeadingBaseExtension(headingBase))
    return instance
  }, [headingBase])

  const html = useMemo(() => sanitizeMarkdownDocumentHtml((marked.parse(source) as string) ?? ''), [marked, source])

  return <div className={classes.root} dangerouslySetInnerHTML={{ __html: html }} />
})

export const Markdown = forwardRef<HTMLDivElement, MarkdownProps>((props, ref) => {
  const { source, headingBase, ...others } = props

  return (
    <Typography ref={ref} {...others}>
      <Suspense fallback={<ContentPlaceholder />}>
        <MarkdownRenderer source={source} headingBase={headingBase} />
      </Suspense>
    </Typography>
  )
})
