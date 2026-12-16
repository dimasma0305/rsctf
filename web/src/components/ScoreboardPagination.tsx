import { FC, useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { ResultPagination } from '@Components/ui/ResultPagination'
import { getPaginationState } from '@Utils/PaginationState'

export const ScoreboardEmptyMessage: FC<{ keyword: string; division: boolean }> = ({ keyword, division }) => {
  const { t } = useTranslation()
  return keyword.trim() || division
    ? t('game.label.score_table.empty', 'No teams match the current filters.')
    : t('game.content.scoreboard.ad.no_teams', 'No teams ranked yet.')
}

interface ScoreboardPaginationProps {
  value: number
  onChange: (page: number) => void
  total: number
  boundaries?: number
  disabled?: boolean
}

/**
 * Shared scoreboard pagination with direct page selection on wider screens
 * and a compact status on narrow screens. It remains visible for a single
 * page so scoreboard footers do not shift as filters and data change.
 */
export const ScoreboardPagination: FC<ScoreboardPaginationProps> = ({ value, onChange, total, boundaries = 1, disabled }) => {
  const { t } = useTranslation()
  const { page, totalPages } = getPaginationState(value, total)

  useEffect(() => {
    if (page !== value) onChange(page)
  }, [onChange, page, value])

  return (
    <ResultPagination
      label={t('game.content.scoreboard.pagination_label', 'Scoreboard result pages')}
      value={page}
      total={totalPages}
      onChange={onChange}
      disabled={disabled}
      boundaries={boundaries}
    />
  )
}
