import assert from 'node:assert/strict'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, resolve } from 'node:path'
import test from 'node:test'
import type TypeScript from 'typescript'
import { BUTTON_SCALE, type ButtonScaleComponent } from './buttonScale'

// Load the project's TypeScript parser at run time; bundling the compiler into the
// test output breaks under the ESM test runner.
const ts: typeof TypeScript = createRequire(resolve('package.json'))(['type', 'script'].join(''))

const sourceFiles = (dir: string, acc: string[] = []) => {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) sourceFiles(path, acc)
    else if (name.endsWith('.tsx')) acc.push(path)
  }
  return acc
}

/** String literals a prop can take: "x", {'x'}, or every literal inside {cond ? 'a' : 'b'}. */
const literalValues = (initializer: TypeScript.JsxAttribute['initializer']): string[] | 'number' | null => {
  if (!initializer) return null
  if (ts.isStringLiteral(initializer)) return [initializer.text]
  if (ts.isJsxExpression(initializer) && initializer.expression) {
    if (ts.isNumericLiteral(initializer.expression)) return 'number'
    const found: string[] = []
    const visit = (node: TypeScript.Node) => {
      if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) found.push(node.text)
      else ts.forEachChild(node, visit)
    }
    visit(initializer.expression)
    return found
  }
  return null
}

test('every Button and ActionIcon stays on the shared button scale', () => {
  const violations: string[] = []
  let checked = 0
  for (const file of sourceFiles('src')) {
    const source = ts.createSourceFile(
      file,
      readFileSync(file, 'utf8'),
      ts.ScriptTarget.Latest,
      true,
      ts.ScriptKind.TSX
    )
    const visit = (node: TypeScript.Node) => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tag = node.tagName.getText(source)
        if (tag in BUTTON_SCALE) {
          checked++
          const scale = BUTTON_SCALE[tag as ButtonScaleComponent]
          for (const attribute of node.attributes.properties) {
            if (!ts.isJsxAttribute(attribute)) continue
            const name = attribute.name.getText(source)
            if (name !== 'variant' && name !== 'size') continue
            const allowed: readonly string[] = scale[name]
            const values = literalValues(attribute.initializer)
            const where = `${file}:${source.getLineAndCharacterOfPosition(node.getStart()).line + 1} <${tag} ${name}>`
            if (values === 'number') violations.push(`${where} uses a pixel size; pick one of ${allowed.join(', ')}`)
            else
              for (const value of values ?? []) {
                if (!allowed.includes(value))
                  violations.push(`${where} "${value}" is off-scale (${allowed.join(', ')})`)
              }
          }
        }
      }
      ts.forEachChild(node, visit)
    }
    visit(source)
  }
  assert.ok(checked > 300, `expected to scan the client's buttons, found ${checked}`)
  assert.deepEqual(violations, [])
})

test('a group of buttons has at most one primary (filled) action', () => {
  const offenders: string[] = []
  const attribute = (open: TypeScript.JsxOpeningLikeElement, name: string, source: TypeScript.SourceFile) => {
    for (const property of open.attributes.properties) {
      if (ts.isJsxAttribute(property) && property.name.getText(source) === name) {
        return property.initializer ? property.initializer.getText(source) : ''
      }
    }
    return null
  }
  const isPrimary = (node: TypeScript.Node, source: TypeScript.SourceFile) => {
    const open = ts.isJsxElement(node) ? node.openingElement : ts.isJsxSelfClosingElement(node) ? node : null
    if (!open || open.tagName.getText(source) !== 'Button') return false
    const variant = attribute(open, 'variant', source)
    // Destructive confirmations may sit next to the main action.
    return (variant === null || variant === '"filled"') && attribute(open, 'color', source) !== '"red"'
  }
  for (const file of sourceFiles('src')) {
    const source = ts.createSourceFile(
      file,
      readFileSync(file, 'utf8'),
      ts.ScriptTarget.Latest,
      true,
      ts.ScriptKind.TSX
    )
    const visit = (node: TypeScript.Node) => {
      if (ts.isJsxElement(node)) {
        const siblings = node.children.map((child) =>
          ts.isJsxExpression(child) && child.expression && ts.isBinaryExpression(child.expression)
            ? child.expression.right
            : child
        )
        if (siblings.filter((child) => isPrimary(child, source)).length > 1) {
          offenders.push(`${file}:${source.getLineAndCharacterOfPosition(node.getStart()).line + 1}`)
        }
      }
      ts.forEachChild(node, visit)
    }
    visit(source)
  }
  assert.deepEqual(offenders, [], 'make the extra actions variant="default" or "subtle"')
})
