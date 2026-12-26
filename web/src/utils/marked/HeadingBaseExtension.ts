import { type MarkedExtension, type Token, type Tokens, walkTokens } from 'marked'

export type HeadingBase = 2 | 3

/**
 * Nest an author's headings under the page that shows them. A document that
 * starts at `#` would otherwise add a second `h1`. The whole outline moves by
 * the same amount, so relative levels survive, and a document that already
 * starts deep enough is left alone.
 */
export const HeadingBaseExtension = (base: HeadingBase): MarkedExtension => ({
  hooks: {
    processAllTokens(tokens) {
      const headings: Tokens.Heading[] = []
      walkTokens(tokens, (token: Token) => {
        if (token.type === 'heading') headings.push(token as Tokens.Heading)
      })
      const offset = base - Math.min(base, ...headings.map((heading) => heading.depth))
      for (const heading of headings) heading.depth = Math.min(6, heading.depth + offset)
      return tokens
    },
  },
})
