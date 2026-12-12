import { CheckIcon } from '@mantine/core'
import type { ReactNode } from 'react'

// Mantine replaces the entire option, including its check, for custom renderers.
export function SelectOptionContent({ checked, children }: { checked?: boolean; children: ReactNode }) {
  return (
    <>
      {children}
      {checked && <CheckIcon size={14} />}
    </>
  )
}
