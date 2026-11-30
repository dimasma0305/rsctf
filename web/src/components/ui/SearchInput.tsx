import { ActionIcon, CloseButton, TextInput, TextInputProps } from '@mantine/core'
import { mdiMagnify } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, useRef } from 'react'
import { useTranslation } from 'react-i18next'

export interface SearchInputProps extends Omit<TextInputProps, 'leftSection' | 'onChange' | 'value'> {
  /** Accessible name. Also the placeholder unless one is given. */
  label: string
  value: string
  onChange: (value: string) => void
  /** Show a clear button while the field has text. Defaults to true. */
  clearable?: boolean
  /** Use the search icon to submit the enclosing form. */
  submitButton?: boolean
  /** Render `label` as a visible field label (for forms and filter rows) instead of only naming the field. */
  visibleLabel?: boolean
}

/**
 * The shared search field: the same icon, size, accessible name, and clear button
 * everywhere a list or table can be filtered.
 */
export const SearchInput: FC<SearchInputProps> = ({
  label,
  value,
  onChange,
  clearable = true,
  submitButton = false,
  visibleLabel = false,
  placeholder,
  type = 'search',
  ...props
}) => {
  const { t } = useTranslation()
  const inputRef = useRef<HTMLInputElement>(null)
  return (
    <TextInput
      {...props}
      ref={inputRef}
      type={type}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
      label={visibleLabel ? label : undefined}
      aria-label={visibleLabel ? undefined : label}
      placeholder={placeholder ?? (visibleLabel ? undefined : label)}
      leftSectionPointerEvents={submitButton ? 'auto' : props.leftSectionPointerEvents}
      leftSection={
        submitButton ? (
          <ActionIcon type="submit" size="md" disabled={props.disabled} aria-label={label}>
            <Icon path={mdiMagnify} size={0.8} aria-hidden="true" />
          </ActionIcon>
        ) : (
          <Icon path={mdiMagnify} size={0.8} aria-hidden="true" />
        )
      }
      rightSection={
        clearable && value && !props.readOnly && !props.disabled ? (
          <CloseButton
            type="button"
            size="sm"
            aria-label={t('common.workspace.clear_search', 'Clear search')}
            onClick={() => {
              onChange('')
              inputRef.current?.focus()
            }}
          />
        ) : undefined
      }
    />
  )
}
