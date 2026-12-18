import { generateColors } from '@mantine/colors-generator'
import {
  Accordion,
  ActionIcon,
  Alert,
  Anchor,
  Avatar,
  Badge,
  Button,
  Card,
  Checkbox,
  Chip,
  Code,
  ColorInput,
  Drawer,
  Loader,
  MantineThemeOverride,
  Menu,
  Modal,
  MultiSelect,
  Notification,
  NumberInput,
  Pagination,
  Paper,
  PasswordInput,
  Popover,
  Radio,
  Select,
  Switch,
  Table,
  Tabs,
  Textarea,
  TextInput,
  Tooltip,
  TooltipFloating,
  createTheme,
  useMantineTheme,
} from '@mantine/core'
import { DateTimePicker } from '@mantine/dates'
import { createStyles } from '@mantine/emotion'
import { useLocalStorage, useMediaQuery } from '@mantine/hooks'
import type { TFunction } from 'i18next'
import { type FormEvent, type MouseEvent, useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ACTION_COLORS } from '@Components/ui/buttonScale'
import { useConfig } from '@Hooks/useConfig'
import tooltipClasses from '@Styles/Tooltip.module.css'
import { DIALOG_DEFAULTS, DIALOG_TRANSITION, DRAWER_TRANSITION, POPOVER_TRANSITION } from './Motion'
import { buildSemanticAccentColors } from './ThemeContrast'

const subtleText = new Map<string, string>([
  [ACTION_COLORS.positive, 'var(--app-positive-text)'],
  [ACTION_COLORS.destructive, 'var(--app-danger-text)'],
  [ACTION_COLORS.warning, 'var(--app-warning-text)'],
])

// Use the same palette for buttons and icon buttons in both color schemes.
const actionColors = (variant: string, color?: string) => {
  if (variant === 'filled' && color === ACTION_COLORS.destructive) {
    return {
      background: 'var(--app-danger-text)',
      text: 'var(--app-action-ink)',
      hover: 'color-mix(in srgb, var(--app-danger-text) 89%, var(--app-text-primary))',
    }
  }
  if (variant === 'filled' && color === ACTION_COLORS.positive) {
    return { background: 'var(--app-positive-fill)', text: 'var(--app-action-ink)', hover: 'var(--app-positive-hover)' }
  }
  if ((!color && variant === 'default') || (variant === 'subtle' && color === ACTION_COLORS.neutral)) {
    return {
      background: variant === 'default' ? 'var(--app-subtle-surface)' : 'transparent',
      text: 'var(--app-text-secondary)',
      hover: 'var(--app-hover-surface)',
      hoverText: 'var(--app-text-primary)',
    }
  }
  if (color) {
    const text = subtleText.get(color)
    if (variant === 'subtle' && text) {
      return { background: 'transparent', text, hover: `var(--mantine-color-${color}-light)`, hoverText: text }
    }
    return
  }
  switch (variant) {
    case 'filled':
      return { background: 'var(--app-action-fill)', text: 'var(--app-action-ink)', hover: 'var(--app-action-hover)' }
    case 'subtle':
      return {
        background: 'transparent',
        text: 'var(--app-accent-text)',
        hover: 'var(--app-accent-surface)',
        hoverText: 'var(--app-accent-surface-text)',
      }
  }
}

const selectDefaults = (t: TFunction) => ({
  radius: 'md',
  checkIconPosition: 'right',
  spellCheck: false,
  nothingFoundMessage: t('admin.content.nothing_found', 'Nothing found'),
  onInput({ target }: FormEvent<HTMLElement>) {
    // Mantine 9 resets the cursor on search but can leave a reference to a removed option.
    if (!(target instanceof HTMLInputElement)) return
    const active = target.getAttribute('aria-activedescendant')
    if (!active) return
    requestAnimationFrame(() => {
      if (target.getAttribute('aria-activedescendant') === active && !target.ownerDocument.getElementById(active)) {
        target.removeAttribute('aria-activedescendant')
      }
    })
  },
  clearSectionMode: 'clear',
  clearButtonProps: {
    'aria-label': t('common.button.clear_selection', 'Clear selection'),
    'aria-hidden': false,
    tabIndex: 0,
    style: { background: 'transparent' },
    onClick({ currentTarget }: MouseEvent<HTMLButtonElement>) {
      // Keyboard activation removes the clear button. Keep focus in this field.
      if (currentTarget === document.activeElement) {
        currentTarget.closest('.mantine-Input-wrapper')?.querySelector<HTMLElement>('[role="combobox"]')?.focus()
      }
    },
  },
  // The input owns keyboard navigation. Scroll the listbox without adding a Tab stop.
  withScrollArea: false,
  attributes: {
    options: { tabIndex: -1 },
    empty: { role: 'option', 'aria-disabled': true, 'aria-selected': false },
  },
} as const)

const CustomTheme: MantineThemeOverride = {
  colors: {
    gray: [
      '#f8fafc',
      '#f1f5f9',
      '#e2e8f0',
      '#cbd5e1',
      '#94a3b8',
      '#64748b',
      '#475569',
      '#334155',
      '#1e293b',
      '#0f172a',
    ],
    brand: [
      '#e6fffb',
      '#ccfbf1',
      '#99f6e4',
      '#5eead4',
      '#2dd4bf',
      '#14b8a6',
      '#0d9488',
      '#0f766e',
      '#115e59',
      '#134e4a',
    ],
    semanticAccent: buildSemanticAccentColors('#0d9488'),
    alert: [
      '#FFB4B4',
      '#FFA0A0',
      '#FF8c8c',
      '#FF7878',
      '#FF6464',
      '#FE5050',
      '#FE3c3c',
      '#FE2828',
      '#FC1414',
      '#FC0000',
    ],
    light: [
      '#FFFFFF',
      '#F8F8F8',
      '#EFEFEF',
      '#E0E0E0',
      '#DFDFDF',
      '#D0D0D0',
      '#CFCFCF',
      '#C0C0C0',
      '#BFBFBF',
      '#B0B0B0',
    ],
    dark: [
      '#f8fafc',
      '#e2e8f0',
      '#cbd5e1',
      '#94a3b8',
      '#64748b',
      '#334155',
      '#1e293b',
      '#111827',
      '#0b1120',
      '#070b14',
    ],
  },
  white: '#ffffff',
  black: '#070b14',
  primaryColor: 'brand',
  primaryShade: { light: 7, dark: 7 },
  autoContrast: true,
  // Black and white have equal WCAG contrast at relative luminance ≈0.179.
  // Choosing on that boundary keeps automatic control text at or above 4.5:1.
  luminanceThreshold: 0.179,
  cursorType: 'pointer',
  respectReducedMotion: true,
  defaultRadius: 'md',
  fontFamily:
    '-apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica Neue, PingFang SC, Microsoft YaHei, Source Han Sans SC, Noto Sans CJK SC, sans-serif',
  fontFamilyMonospace:
    'JetBrains Mono, ui-monospace, SFMono-Regular, Monaco, Consolas, Courier New, monospace, sans-serif',
  headings: {
    fontFamily: 'Lexend, sans-serif',
    fontWeight: '650',
    textWrap: 'balance',
    sizes: {
      h1: { fontSize: 'clamp(1.75rem, 3vw, 2.5rem)', lineHeight: '1.15' },
      h2: { fontSize: 'clamp(1.25rem, 1.7vw, 1.6rem)', lineHeight: '1.3' },
      h3: { fontSize: 'clamp(1.1rem, 1.4vw, 1.3rem)', lineHeight: '1.35' },
    },
  },
  radius: {
    xs: '4px',
    sm: '7px',
    md: '10px',
    lg: '14px',
    xl: '20px',
  },
  shadows: {
    xs: '0 1px 2px rgba(8, 15, 30, 0.05)',
    sm: '0 1px 3px rgba(8, 15, 30, 0.08), 0 1px 2px rgba(8, 15, 30, 0.04)',
    md: '0 8px 24px rgba(8, 15, 30, 0.09)',
    lg: '0 18px 48px rgba(8, 15, 30, 0.13)',
    xl: '0 28px 72px rgba(8, 15, 30, 0.18)',
  },
  breakpoints: {
    xs: '36em',
    sm: '48em',
    md: '62em',
    lg: '75em',
    xl: '88em',
    w18: '1800px',
    w24: '2400px',
    w30: '3000px',
    w36: '3600px',
    w42: '4200px',
    w48: '4800px',
  },
  components: {
    Loader: Loader.extend({
      defaultProps: {
        type: 'bars',
      },
    }),
    Switch: Switch.extend({
      defaultProps: {
        size: 'md',
        withThumbIndicator: false,
      },
      vars: (_, { color }) => ({ root: color ? {} : { '--switch-color': 'var(--app-action-fill)' } }),
    }),
    Modal: Modal.extend({
      defaultProps: {
        ...DIALOG_DEFAULTS,
        transitionProps: DIALOG_TRANSITION,
      },
    }),
    ModalRoot: Modal.Root.extend({
      defaultProps: { transitionProps: DIALOG_TRANSITION },
    }),
    Drawer: Drawer.extend({
      defaultProps: {
        overlayProps: { backgroundOpacity: 0.62 },
        transitionProps: DRAWER_TRANSITION,
      },
    }),
    Popover: Popover.extend({
      defaultProps: {
        transitionProps: POPOVER_TRANSITION,
        withinPortal: true,
        shadow: 'lg',
      },
    }),
    ActionIcon: ActionIcon.extend({
      defaultProps: {
        size: 'lg',
        variant: 'subtle',
        radius: 'md',
      },
      vars: (_, { variant = 'subtle', color }) => {
        const palette = actionColors(variant, color ?? (variant === 'subtle' ? ACTION_COLORS.neutral : undefined))
        if (!palette) return { root: {} }
        return {
          root: {
            '--ai-bg': palette.background,
            '--ai-color': palette.text,
            '--ai-hover': palette.hover,
            '--ai-hover-color': palette.hoverText ?? palette.text,
          },
        }
      },
    }),
    Badge: Badge.extend({
      defaultProps: {
        variant: 'light',
        radius: 'sm',
        autoContrast: true,
      },
    }),
    Chip: Chip.extend({
      defaultProps: {
        // Chip's implicit filled fallback does not emit its contrast variables.
        // Making the same variant explicit lets managed accent colors select
        // black or white text through autoContrast.
        variant: 'filled',
        autoContrast: true,
      },
    }),
    Button: Button.extend({
      defaultProps: {
        radius: 'md',
        autoContrast: true,
      },
      vars: (_, { variant = 'filled', color }) => {
        const palette = actionColors(variant, color)
        if (!palette) return { root: {} }
        return {
          root: {
            '--button-bg': palette.background,
            '--button-color': palette.text,
            '--button-hover': palette.hover,
            '--button-hover-color': palette.hoverText ?? palette.text,
          },
        }
      },
      styles: {
        root: {
          fontWeight: 600,
        },
      },
    }),
    Card: Card.extend({
      defaultProps: {
        radius: 'lg',
        withBorder: false,
      },
    }),
    Paper: Paper.extend({
      defaultProps: {
        radius: 'lg',
        withBorder: false,
      },
    }),
    Alert: Alert.extend({
      defaultProps: {
        radius: 'md',
        variant: 'light',
      },
    }),
    Accordion: Accordion.extend({
      defaultProps: {
        transitionDuration: 180,
        radius: 'md',
        variant: 'separated',
      },
    }),
    Anchor: Anchor.extend({
      defaultProps: {
        underline: 'hover',
        c: 'var(--app-accent-text)',
      },
    }),
    Checkbox: Checkbox.extend({
      defaultProps: {
        radius: 'sm',
      },
      vars: (_, { color, iconColor, variant = 'filled' }) => ({
        root:
          color || iconColor || variant !== 'filled'
            ? {}
            : { '--checkbox-color': 'var(--app-action-fill)', '--checkbox-icon-color': 'var(--app-action-ink)' },
      }),
    }),
    Radio: Radio.extend({
      vars: (_, { color, iconColor, variant = 'filled' }) => ({
        root:
          color || iconColor || variant !== 'filled'
            ? {}
            : { '--radio-color': 'var(--app-action-fill)', '--radio-icon-color': 'var(--app-action-ink)' },
      }),
    }),
    TextInput: TextInput.extend({ defaultProps: { radius: 'md' } }),
    PasswordInput: PasswordInput.extend({ defaultProps: { radius: 'md' } }),
    NumberInput: NumberInput.extend({ defaultProps: { radius: 'md' } }),
    Textarea: Textarea.extend({ defaultProps: { radius: 'md' } }),
    Pagination: Pagination.extend({ defaultProps: { radius: 'md' } }),
    Table: Table.extend({
      defaultProps: {
        highlightOnHover: true,
        verticalSpacing: 'xs',
      },
    }),
    Tabs: Tabs.extend({
      defaultProps: {
        autoContrast: true,
      },
      styles: {
        tab: {
          padding: 'var(--mantine-spacing-xs) var(--mantine-spacing-sm)',
          fontWeight: 650,
        },
      },
    }),
    Avatar: Avatar.extend({
      defaultProps: {
        color: 'brand',
      },
    }),
    Menu: Menu.extend({
      defaultProps: {
        withInitialFocusPlaceholder: false,
        transitionProps: POPOVER_TRANSITION,
        radius: 'md',
        shadow: 'lg',
      },
      styles: {
        item: {
          fontWeight: 500,
        },
      },
    }),
    Code: Code.extend({
      styles: {
        root: {
          fontWeight: 500,
        },
      },
    }),
    Tooltip: Tooltip.extend({
      defaultProps: {
        transitionProps: POPOVER_TRANSITION,
        withArrow: true,
      },
      classNames: tooltipClasses,
    }),
    TooltipFloating: TooltipFloating.extend({
      classNames: tooltipClasses,
    }),
  },
}

export enum ColorProvider {
  Managed = 'Managed',
  Default = 'Default',
  Custom = 'Custom',
}

export interface CustomColor {
  provider: ColorProvider
  color: string
}

export const useCustomColor = () => {
  const [customColor, setCustomColorInner] = useLocalStorage<CustomColor>({
    key: 'custom-theme',
    defaultValue: { provider: ColorProvider.Managed, color: '' } as CustomColor,
    getInitialValueInEffect: false,
    serialize: (value: CustomColor) => {
      if (value.provider === ColorProvider.Custom && /^#[0-9A-F]{6}$/i.test(value.color)) {
        return value.color
      } else if (value.provider === ColorProvider.Managed) {
        return ''
      } else {
        return 'brand'
      }
    },
    deserialize: (value?: string) => {
      if (typeof value !== 'string') return { provider: ColorProvider.Managed, color: '' }

      if (value === 'brand') {
        return { provider: ColorProvider.Default, color: '' }
      } else if (/^#[0-9A-F]{6}$/i.test(value)) {
        return { provider: ColorProvider.Custom, color: value }
      } else {
        return { provider: ColorProvider.Managed, color: '' }
      }
    },
  })

  const setCustomColor = (color: CustomColor) => {
    // validate custom color, do not save invalid values
    if (color.provider === ColorProvider.Custom && !/^#[0-9A-F]{6}$/i.test(color.color)) return

    setCustomColorInner(color)
  }

  // color: null for use platform color, 'brand' for default theme
  //        or hex color string for custom color
  return { customColor, setCustomColor }
}

export const useCustomTheme = () => {
  const { t, i18n } = useTranslation()
  const timeFields = useMemo(
    () => new Intl.DisplayNames(i18n.resolvedLanguage, { type: 'dateTimeField' }),
    [i18n.resolvedLanguage]
  )
  const { config } = useConfig()
  const { customColor } = useCustomColor()

  const resolveManaged = (color: string | null | undefined) => {
    return color && /^#[0-9A-F]{6}$/i.test(color) ? color : null
  }

  const [theme, setTheme] = useState<MantineThemeOverride>(createTheme(CustomTheme))

  useEffect(() => {
    if (customColor.provider === ColorProvider.Default) {
      setTheme(CustomTheme)
      return
    }

    const resolvedColor =
      customColor.provider === ColorProvider.Custom
        ? customColor.color
        : customColor.provider === ColorProvider.Managed
          ? resolveManaged(config.customTheme)
          : null

    if (resolvedColor) {
      setTheme({
        ...CustomTheme,
        colors: {
          ...CustomTheme.colors,
          custom: generateColors(resolvedColor),
          semanticAccent: buildSemanticAccentColors(resolvedColor),
        },
        components: {
          ...CustomTheme.components,
          Avatar: Avatar.extend({
            defaultProps: {
              color: 'custom',
            },
          }),
        },
        primaryColor: 'custom',
      })
    } else {
      setTheme(CustomTheme)
    }
  }, [customColor, config.customTheme])

  const localizedTheme = useMemo(
    () => ({
      ...theme,
      components: {
        ...theme.components,
        Select: Select.extend({ defaultProps: selectDefaults(t) }),
        MultiSelect: MultiSelect.extend({ defaultProps: selectDefaults(t) }),
        Notification: Notification.extend({
          defaultProps: {
            closeButtonProps: {
              'aria-label': t('common.button.dismiss_notification', 'Dismiss notification'),
            },
          },
        }),
        ModalCloseButton: Modal.CloseButton.extend({
          defaultProps: { 'aria-label': t('common.button.close', 'Close') },
        }),
        DrawerCloseButton: Drawer.CloseButton.extend({
          defaultProps: { 'aria-label': t('common.button.close', 'Close') },
        }),
        ColorInput: ColorInput.extend({
          defaultProps: {
            eyeDropperButtonProps: {
              'aria-label': t('common.content.color.eye_dropper', 'Pick a color from the screen'),
              title: t('common.content.color.eye_dropper', 'Pick a color from the screen'),
            },
          },
        }),
        DateTimePicker: DateTimePicker.extend({
          defaultProps: {
            highlightToday: true,
            withCellSpacing: false,
            popoverProps: {
              middlewares: { shift: { crossAxis: true, padding: 8 } },
              width: 'min(calc(7 * var(--app-control-height) + 1.5rem), calc(100% - 1.5rem))',
            },
            previousLabel: t('common.pagination.previous'),
            nextLabel: t('common.pagination.next'),
            timePickerProps: {
              hoursInputLabel: timeFields.of('hour'),
              minutesInputLabel: timeFields.of('minute'),
              secondsInputLabel: timeFields.of('second'),
            },
            clearButtonProps: {
              'aria-label': t('common.button.clear_selection', 'Clear selection'),
              style: { background: 'transparent' },
              onClickCapture({ currentTarget }: MouseEvent<HTMLButtonElement>) {
                // The clear button disappears on activation. Keep keyboard focus on its field.
                currentTarget
                  .closest('.mantine-Input-wrapper')
                  ?.querySelector<HTMLElement>('[data-dates-input]')
                  ?.focus()
              },
            },
            submitButtonProps: { 'aria-label': t('common.button.confirm'), variant: 'filled', size: 'lg' },
          },
        }),
      },
    }),
    [theme, t, timeFields]
  )
  return { theme: localizedTheme }
}

export const useIsMobile = (limit?: number) => {
  const theme = useMantineTheme()
  // Resolve the actual viewport on the first render, including route remounts.
  // Starting with the desktop shell and correcting it in an effect shifts every page.
  const isMobile = useMediaQuery(`(max-width: ${limit ? `${limit}px` : theme.breakpoints.sm})`, undefined, {
    getInitialValueInEffect: false,
  })
  return isMobile
}

interface UseDisplayInputStylesProps {
  ff?: 'monospace' | 'text'
  fw?: React.CSSProperties['fontWeight']
  lh?: React.CSSProperties['lineHeight']
  cs?: React.CSSProperties['cursor']
}

export const useDisplayInputStyles = createStyles(
  (theme, { fw = 'normal', lh = '1.5rem', ff = 'text', cs = 'auto' }: UseDisplayInputStylesProps) => ({
    wrapper: {
      width: '100%',
    },
    input: {
      fontWeight: fw,
      fontFamily: ff === 'text' ? theme.fontFamily : theme.fontFamilyMonospace,
      height: lh,
      lineHeight: lh,
      cursor: cs,
      userSelect: 'none',
      minHeight: '1rem',
      maxHeight: '2rem',
    },
  })
)
