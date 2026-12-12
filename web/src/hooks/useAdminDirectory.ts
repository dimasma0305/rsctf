import { useEffect, useRef, useState } from 'react'
import useSWR from 'swr'
import { requireApiCollection } from '@Utils/ApiCollection'
import type { ArrayResponse } from '@Hooks/useArrayResponse'
import { OnceSWRConfig } from '@Hooks/useConfig'

interface DirectoryApi<T> {
  name: string
  pageSize: number
  list: (query: { count: number; skip: number }) => Promise<{ data: ArrayResponse<T> }>
  search: (query: { hint: string }) => Promise<{ data: ArrayResponse<T> }>
}

export function useAdminDirectory<T>({ name, pageSize, list, search }: DirectoryApi<T>) {
  const [page, setPage] = useState(1)
  const [draft, setDraft] = useState('')
  const [term, setTerm] = useState('')
  const inputRef = useRef<HTMLInputElement>(null)
  const { data, error, isValidating, mutate } = useSWR(
    [`/api/admin/${name}`, 'directory', term, page] as const,
    async ([, , hint, pageNumber]) => {
      const response = hint
        ? await search({ hint })
        : await list({ count: pageSize, skip: (pageNumber - 1) * pageSize })
      return requireApiCollection<T>(response.data, { label: name })
    },
    // A quick return to page one must revalidate even if its last request
    // completed while a different search was on screen.
    { ...OnceSWRConfig, keepPreviousData: false, dedupingInterval: 0 }
  )
  const [rosterTotal, setRosterTotal] = useState(0)
  const total = data?.total ?? (term ? 0 : rosterTotal)
  // Search endpoints return a single bounded set of matches.
  const pages = term ? 1 : Math.max(1, Math.ceil(total / pageSize))
  useEffect(() => {
    if (data && !term) setRosterTotal(data.total)
    if (data && page > pages) setPage(pages)
  }, [data, page, pages, term])

  function submit() {
    const hint = draft.trim()
    if (hint === term && page === 1) void mutate()
    else {
      setTerm(hint)
      setPage(1)
    }
  }

  function changeDraft(value: string) {
    setDraft(value)
    if (!value && term) {
      setTerm('')
      setPage(1)
    }
  }

  return {
    rows: data?.items,
    total,
    current: data ? (page - 1) * pageSize + data.items.length : 0,
    error,
    loading: isValidating,
    refresh: () => mutate(),
    // An unsubmitted draft does not describe the rows on screen.
    filtered: term.length > 0,
    clearSearch: () => {
      changeDraft('')
      inputRef.current?.focus()
    },
    search: { inputRef, value: draft, onChange: changeDraft, onSubmit: submit },
    pager: { page, pages, onChange: setPage },
  }
}
