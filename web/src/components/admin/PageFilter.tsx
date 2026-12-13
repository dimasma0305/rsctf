import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { SearchInput } from '@Components/ui/SearchInput'
import classes from '@Styles/AdminOperations.module.css'

interface PageFilterProps {
  label: string
  placeholder: string
  value: string
  onChange: (value: string) => void
  shown: number
  total?: number
  children?: ReactNode
}

/** Filter only the already loaded page. Leave the server's pagination and totals intact. */
export function PageFilter({ label, placeholder, value, onChange, shown, total, children }: PageFilterProps) {
  const { t } = useTranslation()
  return (
    <div className={classes.pageFilter}>
      <SearchInput
        visibleLabel
        className={classes.search}
        label={label}
        placeholder={placeholder}
        value={value}
        onChange={onChange}
      />
      {children}
      <span role="status" className={classes.matchCount}>
        {total !== undefined && t('admin.operations.matches', { count: shown, total })}
      </span>
    </div>
  )
}
