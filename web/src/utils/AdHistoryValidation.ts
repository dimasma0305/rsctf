export const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === 'object' && !Array.isArray(value)

export const timestamp = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value > 0 && value <= 8.64e15

export const uuid = (value: unknown): value is string =>
  typeof value === 'string' && /^[a-f\d]{8}(?:-[a-f\d]{4}){3}-[a-f\d]{12}$/i.test(value)

export const validJobFinish = (status: unknown, finishedAt: unknown) => {
  switch (status) {
    case 'Queued':
    case 'Running':
      return finishedAt === null
    case 'Succeeded':
    case 'Cancelled':
    case 'Failed':
      return timestamp(finishedAt)
    default:
      return false
  }
}
