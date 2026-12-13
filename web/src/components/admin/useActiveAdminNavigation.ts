import { useLayoutEffect, useRef } from 'react'

/** Reveal a deep-linked section inside its rail without scrolling the form or moving focus. */
export function useActiveAdminNavigation<T extends HTMLElement>(section?: string) {
  const container = useRef<T>(null)
  useLayoutEffect(() => {
    const owner = container.current
    if (!section || !owner) return
    const rail = owner.querySelector<HTMLElement>('[data-admin-rail], [data-orientation="vertical"]')
    const active = rail?.querySelector<HTMLElement>('[aria-current="page"], [aria-selected="true"]')
    if (!rail || !active || rail.scrollHeight <= rail.clientHeight) return

    const bounds = rail.getBoundingClientRect()
    const item = active.getBoundingClientRect()
    if (item.top < bounds.top) rail.scrollTop += item.top - bounds.top - 8
    else if (item.bottom > bounds.bottom) rail.scrollTop += item.bottom - bounds.bottom + 8
  }, [section])
  return container
}
