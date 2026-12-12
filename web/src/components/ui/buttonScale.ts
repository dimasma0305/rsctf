/**
 * The one button scale for the whole client. Mantine's `Button` and `ActionIcon`
 * stay the components; this file fixes which of their looks we use, so the same
 * kind of action looks the same on every page. `buttonScale.test.ts` enforces it.
 *
 * Button
 *   variant: (none) = primary, filled · "default" = secondary, bordered ·
 *            "subtle" = quiet/tertiary. Use ACTION_COLORS for actions with
 *            a specific meaning that must survive changes to the event accent.
 *   size:    (none) = standard · "xs" = dense rows, toolbars, cards.
 *
 * ActionIcon (icon-only button; always give it an aria-label)
 *   variant: (none) = subtle · "default" = bordered, next to secondary buttons ·
 *            "filled" = the primary icon action.
 *   size:    (none) = lg, standard · "md" = dense rows · "xl" = 44px touch target ·
 *            "xs" = inline inside text, inputs, or badges.
 *
 * Need something new? Extend this scale (and the test) instead of a one-off prop.
 */
export const BUTTON_SCALE = {
  Button: {
    variant: ['filled', 'default', 'subtle'],
    size: ['xs', 'sm'],
  },
  ActionIcon: {
    variant: ['subtle', 'default', 'filled'],
    size: ['xs', 'md', 'lg', 'xl'],
  },
} as const

export type ButtonScaleComponent = keyof typeof BUTTON_SCALE

export const ACTION_COLORS = {
  positive: 'teal',
  destructive: 'red',
  warning: 'orange',
  neutral: 'gray',
} as const
