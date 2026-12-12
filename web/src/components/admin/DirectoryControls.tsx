import { Box, Button } from '@mantine/core'
import { mdiMagnify } from '@mdi/js'
import type { RefObject } from 'react'
import { useTranslation } from 'react-i18next'
import { Empty } from '@Components/Empty'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { SearchInput } from '@Components/ui/SearchInput'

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

export function DirectoryPager({
  page,
  pages,
  onChange,
}: {
  page: number
  pages: number
  onChange: (page: number) => void
}) {
  const { t } = useTranslation()
  if (pages <= 1) return null
  return (
    <ResultPagination
      label={t('common.pagination.label', 'Pagination')}
      value={page}
      total={pages}
      onChange={onChange}
    />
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
