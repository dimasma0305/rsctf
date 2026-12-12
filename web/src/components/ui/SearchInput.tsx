import { ActionIcon, CloseButton, TextInput, TextInputProps } from '@mantine/core'
import { useMergedRef } from '@mantine/hooks'
import { mdiMagnify } from '@mdi/js'
import { Icon } from '@mdi/react'
import { FC, Ref, RefObject, useRef } from 'react'
import { useTranslation } from 'react-i18next'

export interface SearchInputProps extends Omit<TextInputProps, 'leftSection' | 'onChange' | 'value'> {
  /** Accessible name. Also the placeholder unless one is given. */
  label: string
  value: string
  onChange: (value: string) => void
  /** Show a clear button while the field has text. Defaults to true. */
  clearable?: boolean
  clearLabel?: string
  inputRef?: RefObject<HTMLInputElement | null>
  /** Forward a composite control's target ref without losing the clear button's focus target. */
  ref?: Ref<HTMLInputElement>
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
  clearLabel,
  inputRef,
  ref: targetRef,
  submitButton = false,
  visibleLabel = false,
  placeholder,
  type = 'search',
  ...props
}) => {
  const { t } = useTranslation()
  const localRef = useRef<HTMLInputElement>(null)
  const ref = inputRef ?? localRef
  const mergedRef = useMergedRef(ref, targetRef)
  const canClear = clearable && !!value && !props.readOnly && !props.disabled
  const clear = () => {
    onChange('')
    ref.current?.focus()
  }
  return (
    <TextInput
      {...props}
      ref={mergedRef}
      data-search-field
      data-mantine-stop-propagation={canClear || undefined}
      type={type}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
      onKeyDown={(event) => {
        props.onKeyDown?.(event)
        if (event.key !== 'Escape' || event.defaultPrevented || event.nativeEvent.isComposing || !canClear) return
        event.preventDefault()
        event.stopPropagation()
        clear()
      }}
      label={visibleLabel ? label : undefined}
      aria-label={visibleLabel ? undefined : label}
      placeholder={placeholder ?? (visibleLabel ? undefined : label)}
      leftSectionPointerEvents={submitButton ? 'auto' : props.leftSectionPointerEvents}
      leftSectionWidth={submitButton ? 'var(--app-control-height)' : undefined}
      rightSectionWidth="var(--app-control-height)"
      rightSectionPointerEvents="auto"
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
        canClear ? (
          <CloseButton
            type="button"
            size="sm"
            iconSize="1.125rem"
            aria-label={clearLabel ?? t('common.workspace.clear_search', 'Clear search')}
            onClick={clear}
          />
        ) : undefined
      }
    />
  )
}
