import { Box, Button, Group, Text } from '@mantine/core'
import { mdiMagnify } from '@mdi/js'
import type { RefObject } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Empty } from '@Components/Empty'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { SearchInput } from '@Components/ui/SearchInput'
import classes from '@Styles/AdminDirectory.module.css'

interface SearchProps {
  id?: string
  inputRef: RefObject<HTMLInputElement | null>
  label: string
  placeholder: string
  value: string
  onChange: (value: string) => void
  onSubmit: () => void
}

export function DirectorySearch({ id, inputRef, label, placeholder, value, onChange, onSubmit }: SearchProps) {
  return (
    <Box
      component="form"
      role="search"
      className={classes.search}
      miw={0}
      onSubmit={(event) => {
        event.preventDefault()
        onSubmit()
      }}
    >
      <SearchInput
        id={id}
        inputRef={inputRef}
        label={label}
        visibleLabel
        placeholder={placeholder}
        value={value}
        onChange={onChange}
        submitButton
        enterKeyHint="search"
      />
    </Box>
  )
}

interface DirectoryPagerProps {
  name: 'games' | 'teams' | 'users'
  current: number
  count?: number
  total: number
  loading: boolean
  page: number
  pages: number
  onChange: (page: number) => void
}

export function DirectoryPager({ name, current, count, total, loading, page, pages, onChange }: DirectoryPagerProps) {
  const { t } = useTranslation()
  const range = count && count > 1 && pages > 1 ? `${current - count + 1}–${current}` : current
  return (
    <Group gap="sm" className={classes.pager}>
      <Text size="sm" aria-live="polite" aria-atomic="true" aria-busy={loading}>
        {count !== undefined && (
          <Trans i18nKey={`admin.content.${name}.stats`} values={{ current: range, total }}>
            _<strong>_</strong>_
          </Trans>
        )}
      </Text>
      {pages > 1 && (
        <ResultPagination
          label={t('common.pagination.label', 'Pagination')}
          value={page}
          total={pages}
          onChange={onChange}
        />
      )}
    </Group>
  )
}

interface DirectoryEmptyProps {
  filtered: boolean
  emptyLabel: string
  onClear: () => void
}

export function DirectoryEmpty({ filtered, emptyLabel, onClear }: DirectoryEmptyProps) {
  const { t } = useTranslation()
  if (!filtered) return <Empty title={emptyLabel} />
  return (
    <Empty
      title={t('common.workspace.no_matches', 'No matches found')}
      mdiPath={mdiMagnify}
      action={
        <Button type="button" variant="default" onClick={onClear}>
          {t('common.workspace.clear_search', 'Clear search')}
        </Button>
      }
    />
  )
}
