/** Voluntary text receives an additional scrub; unknown challenge answers cannot be inferred. */
export function scrubFeedback(text: string): string {
  return text
    .split(/\s+/)
    .filter(Boolean)
    .map((word) => {
      const lower = word.toLowerCase()
      return /[{}@=]/.test(word) ||
        word.includes('://') ||
        word.length > 80 ||
        lower.includes('token') ||
        lower.includes('password')
        ? '[redacted]'
        : word
    })
    .join(' ')
}
