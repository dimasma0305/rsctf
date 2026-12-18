import type { FlagProgress } from '@Api'

export const validFlagProgress = (value: unknown): FlagProgress | null => {
  if (!value || typeof value !== 'object') return null
  const { completed, required } = value as Partial<FlagProgress>
  if (
    typeof completed !== 'number' ||
    typeof required !== 'number' ||
    !Number.isSafeInteger(completed) ||
    !Number.isSafeInteger(required) ||
    completed < 0 ||
    required <= 0 ||
    completed > required
  )
    return null
  return { completed, required }
}

export const flagProgressText = (value: unknown): string | null => {
  const progress = validFlagProgress(value)
  return progress ? `${progress.completed}/${progress.required}` : null
}
