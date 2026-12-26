import { Marked } from 'marked'
import assert from 'node:assert/strict'
import test from 'node:test'
import { type HeadingBase, HeadingBaseExtension } from './HeadingBaseExtension'

const levels = (source: string, base: HeadingBase) =>
  [...(new Marked(HeadingBaseExtension(base)).parse(source) as string).matchAll(/<h(\d)/g)].map((match) =>
    Number(match[1])
  )

test('an author outline nests under the page heading and keeps its relative levels', () => {
  assert.deepEqual(levels('# Schedule\n\n## Day one\n\n# Rules', 2), [2, 3, 2])
  assert.deepEqual(levels('# Schedule\n\n## Day one', 3), [3, 4])
  assert.deepEqual(levels('> # Quoted\n\n## Next', 2), [2, 3])
})

test('headings that already nest correctly stay put and never pass h6', () => {
  assert.deepEqual(levels('## Schedule\n\n### Day one', 2), [2, 3])
  assert.deepEqual(levels('#### Deep', 3), [4])
  assert.deepEqual(levels('# Top\n\n###### Deepest', 3), [3, 6])
  assert.deepEqual(levels('No headings, only `# code`', 2), [])
})

test('one renderer does not carry an offset into the next document', () => {
  const marked = new Marked(HeadingBaseExtension(2))
  assert.match(marked.parse('# One') as string, /<h2/)
  assert.match(marked.parse('## Two') as string, /<h2/)
})
