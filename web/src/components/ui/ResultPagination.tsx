import { ActionIcon, Button, Group, Pagination, Popover, TextInput, VisuallyHidden } from '@mantine/core'
import { mdiArrowRight, mdiChevronDown } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { getPaginationState } from '@Utils/PaginationState'
import classes from '@Styles/ResultPagination.module.css'

interface ResultPaginationProps {
  label: string
  value: number
  total: number
  onChange: (page: number) => void
  boundaries?: number
  withEdges?: boolean
  disabled?: boolean
  announce?: boolean
  className?: string
}

type JumpProps = Pick<ResultPaginationProps, 'value' | 'total' | 'disabled' | 'onChange'>

function PageJump({ value, total, disabled, onChange }: JumpProps) {
  const { t } = useTranslation()
  const trigger = useRef<HTMLButtonElement>(null)
  const [opened, setOpened] = useState(false)
  const [draft, setDraft] = useState('')
  const requested = Number(draft)
  const valid = /^\d+$/.test(draft) && Number.isSafeInteger(requested) && requested >= 1 && requested <= total
  const jumpLabel = t('common.pagination.jump', 'Go to page')
  const position = `${value} / ${total}`

  // Restore focus synchronously so a page can then move it to its results heading.
  const close = () => {
    setOpened(false)
    trigger.current?.focus({ preventScroll: true })
  }

  return (
    <Popover
      position="top"
      opened={opened && !disabled}
      onChange={(next) => (next ? setOpened(true) : close())}
      trapFocus
      returnFocus={false}
      width="min(15rem, 90vw)"
    >
      <Popover.Target>
        <Button
          ref={trigger}
          className={classes.jump}
          variant="default"
          aria-label={total > 1 ? `${position}, ${jumpLabel}` : position}
          title={jumpLabel}
          disabled={disabled || total === 1}
          rightSection={total > 1 && <Icon path={mdiChevronDown} size={0.7} />}
          onClick={() => {
            setDraft(String(value))
            setOpened(!opened)
          }}
        >
          {position}
        </Button>
      </Popover.Target>
      <Popover.Dropdown>
        <form
          onSubmit={(event) => {
            event.preventDefault()
            event.stopPropagation()
            if (!valid || disabled) return
            close()
            if (requested !== value) onChange(requested)
          }}
        >
          <Group align="end" wrap="nowrap" gap="xs">
            <TextInput
              data-autofocus
              label={jumpLabel}
              description={`1 – ${total}`}
              inputMode="numeric"
              autoComplete="off"
              value={draft}
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => setDraft(event.currentTarget.value)}
            />
            <ActionIcon type="submit" aria-label={jumpLabel} variant="filled" disabled={!valid}>
              <Icon path={mdiArrowRight} size={0.8} />
            </ActionIcon>
          </Group>
        </form>
      </Popover.Dropdown>
    </Popover>
  )
}

export function ResultPagination({
  label,
  value,
  total,
  onChange,
  disabled,
  boundaries = 1,
  withEdges,
  announce = true,
  className,
}: ResultPaginationProps) {
  const { t } = useTranslation()
  const { page, totalPages } = getPaginationState(value, total)
  const status = t('common.pagination.page_of', { page, total: totalPages })
  const edges = withEdges && totalPages > 5

  return (
    <nav aria-label={label} className={[classes.nav, className].filter(Boolean).join(' ')}>
      <Pagination.Root
        disabled={disabled}
        value={page}
        onChange={onChange}
        total={totalPages}
        boundaries={boundaries}
        getItemProps={(page) => ({ 'aria-label': t('common.pagination.page', { page }) })}
      >
        <Group gap={4} wrap="nowrap" className={classes.track}>
          {edges && <Pagination.First className={classes.edge} aria-label={t('common.pagination.first')} />}
          <Pagination.Previous aria-label={t('common.pagination.previous')} />
          <span className={classes.numbers}>
            <Pagination.Items />
          </span>
          <PageJump value={page} total={totalPages} disabled={disabled} onChange={onChange} />
          <Pagination.Next aria-label={t('common.pagination.next')} />
          {edges && <Pagination.Last className={classes.edge} aria-label={t('common.pagination.last')} />}
        </Group>
      </Pagination.Root>
      {announce && (
        <VisuallyHidden aria-live="polite" aria-atomic="true">
          {status}
        </VisuallyHidden>
      )}
    </nav>
  )
}
