import { generateColors } from '@mantine/colors-generator'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { buildSemanticAccentColors, contrastRatio } from './ThemeContrast'

const LIGHT_SURFACE = '#ffffff'
const DARK_SURFACE = '#111a29'

const mixHex = (foreground: string, background: string, foregroundWeight: number) => {
  const channels = (color: string) => {
    const value = color.replace('#', '')
    return [0, 2, 4].map((offset) => Number.parseInt(value.slice(offset, offset + 2), 16))
  }
  const front = channels(foreground)
  const back = channels(background)
  const mixed = front.map((channel, index) =>
    Math.round(channel * foregroundWeight + back[index] * (1 - foregroundWeight))
  )

  return `#${mixed.map((channel) => channel.toString(16).padStart(2, '0')).join('')}`
}

test('semantic accents remain contrast-safe for arbitrary configured colors', () => {
  const colors = ['#0d9488', '#e33f3d', '#ffff00', '#00ff00', '#ff00ff', '#ffffff', '#000000', '#777777']

  for (const color of colors) {
    const semantic = buildSemanticAccentColors(color)

    assert.ok(contrastRatio(semantic[0], LIGHT_SURFACE) >= 4.5, `${color} light text`)
    for (const surface of ['#f5f7fb', '#eef2f7', '#f8fafc']) {
      assert.ok(contrastRatio(semantic[0], surface) >= 4.5, `${color} text on ${surface}`)
    }
    for (const surface of [DARK_SURFACE, '#1b283b', '#1e293b']) {
      assert.ok(contrastRatio(semantic[1], surface) >= 4.5, `${color} dark text on ${surface}`)
      assert.ok(contrastRatio(semantic[3], surface) >= 3, `${color} dark border on ${surface}`)
    }
    assert.ok(contrastRatio(semantic[2], LIGHT_SURFACE) >= 3, `${color} light border`)
  }
})

test('light and dark control borders keep at least 3:1 contrast', () => {
  const css = readFileSync('src/styles/App.css', 'utf8')
  const schemes = [{ name: 'light' }, { name: 'dark' }]

  for (const scheme of schemes) {
    const block = css.match(new RegExp(`\\[data-mantine-color-scheme='${scheme.name}'\\] \\{([\\s\\S]*?)\\n\\}`))?.[1]
    const border = block?.match(/--app-control-border:\s*(#[0-9a-f]{6})/i)?.[1]
    const surface = block?.match(/--app-subtle-surface:\s*(#[0-9a-f]{6})/i)?.[1]

    assert.ok(border, `${scheme.name} control border token exists`)
    assert.ok(surface, `${scheme.name} control surface token exists`)
    assert.ok(contrastRatio(border, surface) >= 3, `${scheme.name} control border`)
  }
})

test('active accent-surface text stays AA-safe for arbitrary configured colors', () => {
  const css = readFileSync('src/styles/App.css', 'utf8')
  const lightText = css
    .match(/\[data-mantine-color-scheme='light'\] \{([\s\S]*?)\n\}/)?.[1]
    ?.match(/--app-accent-surface-text:\s*(#[0-9a-f]{6})/i)?.[1]
  const darkText = css
    .match(/\[data-mantine-color-scheme='dark'\] \{([\s\S]*?)\n\}/)?.[1]
    ?.match(/--app-accent-surface-text:\s*(#[0-9a-f]{6})/i)?.[1]

  assert.ok(lightText, 'light active text token exists')
  assert.ok(darkText, 'dark active text token exists')

  for (const color of ['#0d9488', '#ffff00', '#00ff00', '#ff00ff', '#ffffff', '#000000', '#777777']) {
    const palette = generateColors(color)
    const lightAccentSurface = mixHex(palette[1], '#ffffff', 0.76)
    const darkAccentSurface = mixHex(palette[9], DARK_SURFACE, 0.34)

    assert.ok(contrastRatio(lightText, lightAccentSurface) >= 4.5, `${color} light active text`)
    assert.ok(contrastRatio(darkText, darkAccentSurface) >= 4.5, `${color} dark active text`)
  }
})

test('active admin navigation consumes the contrast-safe surface text token', () => {
  const css = readFileSync('src/styles/components/AppNavbar.module.css', 'utf8')
  const activeRule = css.match(/\.link\[data-active\]\s*\{([\s\S]*?)\n\}/)?.[1]

  assert.ok(activeRule, 'active admin navigation rule exists')
  assert.match(activeRule, /color:\s*var\(--app-accent-surface-text\);/)
  assert.doesNotMatch(activeRule, /color:\s*var\(--app-accent-text\);/)
})

test('light status badges retain readable text on their tinted backgrounds', () => {
  const css = readFileSync('src/styles/App.css', 'utf8')
  assert.match(css, /\.mantine-Badge-root\[data-variant='light'\]\s*\{\s*color:\s*var\(--app-text-primary\);/)
  for (const tint of ['#0d9488', '#ffff00', '#ff8800', '#ff00ff', '#ffffff', '#000000']) {
    assert.ok(contrastRatio('#0f172a', mixHex(tint, '#ffffff', 0.1)) >= 4.5)
    assert.ok(contrastRatio('#f1f5f9', mixHex(tint, DARK_SURFACE, 0.2)) >= 4.5)
  }
})

test('filled buttons, badges, and chips automatically choose contrast-safe text', () => {
  const source = readFileSync('src/utils/ThemeOverride.ts', 'utf8')
  const badgeDefaults = source.match(/Badge\.extend\(\{\s*defaultProps:\s*\{([\s\S]*?)\n\s*\},\s*\}\)/)?.[1]
  const buttonDefaults = source.match(/Button\.extend\(\{\s*defaultProps:\s*\{([\s\S]*?)\n\s*\},/)?.[1]
  const chipDefaults = source.match(/Chip\.extend\(\{\s*defaultProps:\s*\{([\s\S]*?)\n\s*\},\s*\}\)/)?.[1]
  const threshold = Number(source.match(/luminanceThreshold:\s*([0-9.]+),/)?.[1])

  assert.ok(badgeDefaults, 'global badge defaults exist')
  assert.match(badgeDefaults, /autoContrast:\s*true,/)
  assert.ok(buttonDefaults, 'global button defaults exist')
  assert.match(buttonDefaults, /autoContrast:\s*true,/)
  assert.ok(chipDefaults, 'global chip defaults exist')
  assert.match(chipDefaults, /variant:\s*'filled',/)
  assert.match(chipDefaults, /autoContrast:\s*true,/)
  assert.equal(threshold, 0.179)

  for (const color of ['#0d9488', '#3c94be', '#ffff00', '#00ff00', '#ff00ff', '#ffffff', '#000000', '#777777']) {
    for (const background of generateColors(color)) {
      const blackContrast = contrastRatio(background, '#000000')
      const luminance = blackContrast * 0.05 - 0.05
      const foreground = luminance > threshold ? '#000000' : '#ffffff'
      assert.ok(contrastRatio(foreground, background) >= 4.5, `${color} ${background} automatic text`)
    }
  }
})

test('active tabs and notification controls retain accessible defaults', () => {
  const source = readFileSync('src/utils/ThemeOverride.ts', 'utf8')
  const css = readFileSync('src/styles/App.css', 'utf8')
  const timelineCss = readFileSync('src/styles/components/GanttTimeline.module.css', 'utf8')
  const tabDefaults = source.match(/Tabs\.extend\(\{\s*defaultProps:\s*\{([\s\S]*?)\n\s*\},/)?.[1]
  const notificationDefaults = source.match(
    /Notification\.extend\(\{\s*defaultProps:\s*\{([\s\S]*?)\n\s*\},\s*\}\)/
  )?.[1]
  const activeTabRule = css.match(
    /\.mantine-Tabs-tab\[data-active\]:not\(\[data-variant='pills'\]\)\s*\{([\s\S]*?)\n\}/
  )?.[1]
  const inactiveTabRule = css.match(/\.mantine-Tabs-tab:not\(\[data-variant='pills'\]\)\s*\{([\s\S]*?)\n\}/)?.[1]
  const todayRule = timelineCss.match(/\.dayCell\[data-today\]\s*\{([\s\S]*?)\n\}/)?.[1]

  assert.ok(tabDefaults, 'global tab defaults exist')
  assert.match(tabDefaults, /autoContrast:\s*true,/)
  assert.ok(inactiveTabRule, 'surface tab rule exists')
  assert.match(inactiveTabRule, /color:\s*var\(--app-text-secondary\);/)
  assert.ok(activeTabRule, 'active tab rule exists')
  assert.match(activeTabRule, /color:\s*var\(--app-text-primary\);/)
  assert.doesNotMatch(activeTabRule, /--app-accent-text/)
  assert.ok(todayRule, 'timeline today rule exists')
  assert.match(todayRule, /color:\s*var\(--mantine-primary-color-contrast\);/)
  assert.doesNotMatch(todayRule, /--mantine-color-white/)

  assert.ok(notificationDefaults, 'global notification defaults exist')
  assert.match(notificationDefaults, /closeButtonProps:/)
  assert.match(notificationDefaults, /'aria-label':\s*t\('common.button.dismiss_notification', 'Dismiss notification'\)/)
})

test('workspace surfaces have visible boundaries and semantic accent variables resolve', () => {
  const css = readFileSync('src/styles/App.css', 'utf8')
  const typographyCss = readFileSync('src/styles/shared/Typography.module.css', 'utf8')

  assert.equal((css.match(/--app-surface-border:\s*#[0-9a-f]+;/g) ?? []).length, 2)
  assert.match(css, /\.mantine-Card-root,[\s\S]*?border-color:\s*var\(--app-surface-border\);/)
  assert.match(css, /\.mantine-Modal-content,[\s\S]*?border:\s*1px solid var\(--app-surface-border\);/)
  assert.match(css, /--app-accent-text:\s*var\(--mantine-color-semanticAccent-[01]\)/)
  assert.equal((typographyCss.match(/color:\s*var\(--app-accent-text\);/g) ?? []).length, 2)
  assert.doesNotMatch(typographyCss, /:where\((?:a, )?strong\)[\s\S]*?mantine-primary-color-[56]/)
  assert.doesNotMatch(css, /--mantine-color-semantic-accent-/)
})
