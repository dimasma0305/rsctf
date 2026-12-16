import { ActionIcon, Code, CopyButton, Group, Stack, Tooltip } from '@mantine/core'
import { mdiCheck, mdiContentCopy } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useTranslation } from 'react-i18next'
import classes from '@Styles/AdminBuilds.module.css'
import { describeBuildImage } from '@Utils/AdminBuildImages'

interface BuildImageReferenceProps {
  imageRef?: string | null
  digest?: string | null
}

export const BuildImageReference = ({ imageRef, digest }: BuildImageReferenceProps) => {
  const { t } = useTranslation()
  const image = describeBuildImage(imageRef, digest)
  if (!image) return null

  return (
    <Group gap="xs" wrap="nowrap" miw={0}>
      <Stack gap={2} miw={0} align="flex-start">
        {image.name && (
          <Code className={classes.imageReference} title={image.reference}>
            {image.name}
          </Code>
        )}
        {image.shortDigest && (
          <Code className={classes.imageReference} title={image.digest}>
            {image.shortDigest}
          </Code>
        )}
      </Stack>
      <CopyButton value={image.reference} timeout={1500}>
        {({ copied, copy }) => {
          const label = copied ? t('admin.button.builds.copied') : t('common.button.copy')
          return (
            <Tooltip label={label}>
              <ActionIcon
                variant="subtle"
                color={copied ? 'teal' : 'gray'}
                aria-label={`${label} — ${image.name || image.shortDigest}`}
                onClick={copy}
              >
                <Icon path={copied ? mdiCheck : mdiContentCopy} size={0.8} />
              </ActionIcon>
            </Tooltip>
          )
        }}
      </CopyButton>
    </Group>
  )
}
