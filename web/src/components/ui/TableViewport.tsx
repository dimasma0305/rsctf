import { ScrollArea, type ScrollAreaProps } from '@mantine/core'
import classes from '@Styles/TableViewport.module.css'

/** Also used by tables that provide their own viewport attributes. */
export const tableScrollProps = {
  type: 'auto',
  offsetScrollbars: 'present',
  classNames: classes,
} as const

type TableViewportProps = Pick<
  ScrollAreaProps,
  'children' | 'viewportRef' | 'h' | 'mih' | 'w' | 'visibleFrom' | 'className'
> & {
  label: string
}

/** The keyboard stop and accessible name belong on the element that actually scrolls. */
export function TableViewport({ label, ...props }: TableViewportProps) {
  return (
    <ScrollArea
      {...tableScrollProps}
      {...props}
      viewportProps={{ role: 'region', tabIndex: 0, 'aria-label': label }}
    />
  )
}
