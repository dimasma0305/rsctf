import { ActionIcon, Avatar, Badge, Group, ThemeIcon, Tooltip, UnstyledButton } from '@mantine/core'
import { mdiCheck, mdiChevronRight, mdiDeleteOutline, mdiFileDownloadOutline, mdiMagnify } from '@mdi/js'
import { Icon } from '@mdi/react'
import dayjs from 'dayjs'
import { FC, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { PropsWithItem, SelectableItem, SelectableItemComponent, SelectableItemProps } from '@Components/ScrollSelect'
import { useChallengeCategoryLabelMap, HunamizeSize } from '@Utils/Shared'
import { ChallengeCategory, ChallengeTrafficModel, ChallengeType, FileRecord, TeamTrafficModel } from '@Api'
import classes from '@Styles/TrafficItems.module.css'
import { ActionIconWithConfirm } from './ActionIconWithConfirm'

interface InventoryChoiceProps extends SelectableItemProps {
  leading: ReactNode
  name: string
  children: ReactNode
}

const InventoryChoice: FC<InventoryChoiceProps> = ({ leading, name, active, children, ...props }) => (
  <SelectableItem {...props} active={active} aria-pressed={Boolean(active)}>
    {leading}
    <span className={classes.copy}>
      <bdi className={classes.name}>{name}</bdi>
      <span className={classes.meta}>{children}</span>
    </span>
    <Icon path={active ? mdiCheck : mdiChevronRight} size={0.85} className={classes.indicator} aria-hidden="true" />
  </SelectableItem>
)

export const ChallengeItem: SelectableItemComponent<ChallengeTrafficModel> = (itemProps) => {
  const { item, ...props } = itemProps
  const challengeCategoryLabelMap = useChallengeCategoryLabelMap()
  const data = challengeCategoryLabelMap.get(item.category as ChallengeCategory)!
  const type = item.type === ChallengeType.DynamicContainer ? 'dyn' : 'sta'
  const { t } = useTranslation()

  return (
    <InventoryChoice
      {...props}
      name={item.title || t('common.label.challenge')}
      leading={
        <ThemeIcon color={data.color} variant="light" size={32} radius="md" aria-hidden="true">
          <Icon path={data.icon} size={0.85} />
        </ThemeIcon>
      }
    >
      <Badge component="span" color={data.color} size="xs" variant="dot">
        {type}
      </Badge>
      <span>
        {item.count} {t('common.label.team')}
      </span>
    </InventoryChoice>
  )
}

export const TeamItem: SelectableItemComponent<TeamTrafficModel> = (itemProps) => {
  const { item, ...props } = itemProps

  const { t } = useTranslation()

  return (
    <InventoryChoice
      {...props}
      name={item.name || t('common.label.team')}
      leading={
        <Avatar imageProps={{ loading: 'lazy' }} aria-hidden="true" src={item.avatar} radius="xl" size={32}>
          {item.name?.slice(0, 1) ?? 'T'}
        </Avatar>
      }
    >
      {item.division && <span className={classes.division}>{item.division}</span>}
      <span>
        {item.count} {t('game.label.traffic')}
      </span>
    </InventoryChoice>
  )
}

export interface FileItemProps extends SelectableItemProps {
  t: (key: string) => string
  disabled: boolean
  locale: string
  onDownload: (file: FileRecord) => void
  onDelete: (file: FileRecord) => Promise<void>
  onInspect?: (file: FileRecord) => void
}

export const FileItem: FC<PropsWithItem<FileItemProps, FileRecord>> = (itemProps) => {
  const { item, onDownload, onDelete, onInspect, disabled, t, locale } = itemProps

  return (
    <div className={classes.file} data-disabled={disabled || undefined}>
      <UnstyledButton
        type="button"
        className={classes.download}
        disabled={disabled}
        aria-label={`${t('common.label.download')}: ${item.fileName ?? ''}`}
        onClick={() => onDownload(item)}
      >
        <Icon path={mdiFileDownloadOutline} size={0.95} className={classes.fileIcon} aria-hidden="true" />
        <span className={classes.copy}>
          <bdi className={classes.name}>{item.fileName}</bdi>
          <span className={classes.meta}>
            <span>{dayjs(item.updateTime).locale(locale).format('SL LTS')}</span>
            <span className={classes.size}>{HunamizeSize(item.size ?? 0)}</span>
          </span>
        </span>
      </UnstyledButton>
      <Group gap={4} wrap="nowrap" className={classes.fileActions}>
        {onInspect && (
          <Tooltip label={t('game.label.flow.inspect_action')}>
            <ActionIcon
              aria-label={t('game.label.flow.inspect_action')}
              disabled={disabled}
              onClick={() => onInspect(item)}
            >
              <Icon path={mdiMagnify} size={0.9} aria-hidden="true" />
            </ActionIcon>
          </Tooltip>
        )}
        <ActionIconWithConfirm
          iconPath={mdiDeleteOutline}
          color="red"
          confirmLabel={t('common.modal.delete')}
          message={t('game.content.traffic.delete_confirm')}
          disabled={disabled}
          onClick={() => onDelete(item)}
        />
      </Group>
    </div>
  )
}
