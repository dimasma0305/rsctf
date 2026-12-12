import { ActionIcon, Button, Text } from '@mantine/core'
import { mdiChevronDoubleLeft, mdiChevronLeft, mdiChevronRight } from '@mdi/js'
import { Icon } from '@mdi/react'
import { type ReactNode, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { SearchInput } from '@Components/ui/SearchInput'
import classes from './MonitorFeedToolbar.module.css'

interface MonitorFeedToolbarProps {
  children: ReactNode
  action?: ReactNode
  searchLabel: string
  search: string
  onSearchChange: (value: string) => void
  filterActive: boolean
  onResetFilter: () => void
  page: number
  hasNext: boolean
  onPageChange: (page: number) => void
}

/** Feed snapshots have no total. Only a full server page can offer another page. */
export function MonitorFeedToolbar({
  children,
  action,
  searchLabel,
  search,
  onSearchChange,
  filterActive,
  onResetFilter,
  page,
  hasNext,
  onPageChange,
}: MonitorFeedToolbarProps) {
  const { t } = useTranslation()
  const input = useRef<HTMLInputElement>(null)
  const firstLabel = t('common.pagination.first', 'First page')
  const previousLabel = t('common.pagination.previous', 'Previous page')
  const nextLabel = t('common.pagination.next', 'Next page')
  const changeSearch = (value: string) => {
    onSearchChange(value)
    onPageChange(1)
  }

  return (
    <div className={classes.toolbar}>
      <SearchInput
        inputRef={input}
        visibleLabel
        label={searchLabel}
        placeholder={[t('common.label.user'), t('common.label.team')].join(', ')}
        value={search}
        onChange={changeSearch}
      />
      {children}
      <div className={classes.actions}>
        <Button
          variant="subtle"
          size="xs"
          disabled={!search && !filterActive}
          onClick={() => {
            changeSearch('')
            onResetFilter()
            input.current?.focus()
          }}
        >
          {t('common.workspace.reset_filters', 'Reset filters')}
        </Button>
        {action}
      </div>
      <nav className={classes.pager} aria-label={t('common.pagination.label', 'Pagination')}>
        <ActionIcon aria-label={firstLabel} title={firstLabel} disabled={page <= 1} onClick={() => onPageChange(1)}>
          <Icon path={mdiChevronDoubleLeft} size={0.9} aria-hidden="true" />
        </ActionIcon>
        <ActionIcon
          aria-label={previousLabel}
          title={previousLabel}
          disabled={page <= 1}
          onClick={() => onPageChange(page - 1)}
        >
          <Icon path={mdiChevronLeft} size={0.9} aria-hidden="true" />
        </ActionIcon>
        <Text size="sm" fw={600} role="status" aria-atomic="true" className={classes.page}>
          {t('common.pagination.page', { page })}
        </Text>
        <ActionIcon aria-label={nextLabel} title={nextLabel} disabled={!hasNext} onClick={() => onPageChange(page + 1)}>
          <Icon path={mdiChevronRight} size={0.9} aria-hidden="true" />
        </ActionIcon>
      </nav>
    </div>
  )
}
