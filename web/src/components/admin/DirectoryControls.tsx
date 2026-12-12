import { ActionIcon, Box, Group, Text } from '@mantine/core'
import { mdiArrowLeftBold, mdiArrowRightBold } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useTranslation } from 'react-i18next'
import { SearchInput } from '@Components/ui/SearchInput'

interface SearchProps {
  id?: string
  label: string
  placeholder: string
  value: string
  onChange: (value: string) => void
  onSubmit: () => void
}

export function DirectorySearch({ id, label, placeholder, value, onChange, onSubmit }: SearchProps) {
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
    <Box component="nav" aria-label={t('common.pagination.label', 'Pagination')}>
      <Group gap="xs" wrap="nowrap">
        <ActionIcon
          size="xl"
          disabled={page <= 1}
          aria-label={t('common.pagination.previous', 'Previous page')}
          onClick={() => onChange(page - 1)}
        >
          <Icon path={mdiArrowLeftBold} size={1} aria-hidden="true" />
        </ActionIcon>
        <Text size="sm" aria-live="polite">
          {t('common.pagination.page_of', { defaultValue: 'Page {{page}} of {{total}}', page, total: pages })}
        </Text>
        <ActionIcon
          size="xl"
          disabled={page >= pages}
          aria-label={t('common.pagination.next', 'Next page')}
          onClick={() => onChange(page + 1)}
        >
          <Icon path={mdiArrowRightBold} size={1} aria-hidden="true" />
        </ActionIcon>
      </Group>
    </Box>
  )
}
