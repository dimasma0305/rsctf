# Frontend quality and accessibility

## Product and code fit

- Before designing UI, inspect the rendered neighboring workflows and inventory the
  shared components and patterns already used for the same interaction. Prefer the
  established option with the best semantic, visual, responsive, and accessibility
  fit; reuse or compose it instead of creating a slightly different look-alike.
- Use the existing Mantine, CSS-module, navigation, page-header, API-hook, locale, and
  theme patterns. Add a new component only when the existing choices cannot represent
  the requested behavior cleanly, and document that reason in the implementation
  handoff or review evidence.
- Derive behavior from the effective `/api/config` and game DTOs. Do not hard-code a
  login method, connection mode, donation provider, VPN behavior, event type, or
  registration policy that can differ by deployment or event.
- Keep server authorization authoritative. Protected routes should redirect or show a
  clear authenticated state, but must not rely on route hiding to protect data.
- Status notices must explain the condition, its scope and impact, and a useful next
  action. Use an accessible disclosure when details would crowd the normal layout;
  never rely on hover-only text. Do not claim someone was notified without backend
  evidence, or present an event-wide count as a fault in the current team's service.
- Reuse SWR keys and mutate the correct cache after writes. Avoid a second profile or
  config cache with different semantics.

## Shared UI primitives

Use the shared kit in `web/src/components/ui/` instead of hand-building these
patterns. Each owns one look and one accessibility contract; extend it with a prop
when a page needs something new, rather than writing a local look-alike.

| Need | Component | Replaces |
| --- | --- | --- |
| Error, warning, info, or success notice | `StatusAlert` (`tone`) | `<Alert color=... icon=...>` |
| Spinner while a section or page loads | `LoadingState` (`variant`) | `<Center><Loader/></Center>` |
| Filter field for a list or table | `SearchInput` | `TextInput` + `mdiMagnify` |
| Bordered page section with heading/actions | `SectionCard` | `<Paper withBorder>` + `<Title>` |
| Number with a label (compact or tile) | `Metric` | local `*Metric` components |

Buttons use one scale, defined in `web/src/components/ui/buttonScale.ts` and enforced
for every `Button`/`ActionIcon` by `buttonScale.test.ts`:

- `Button` variant: none (primary, filled), `default` (secondary), `subtle` (quiet);
  add `color="red"` for destructive actions. Size: none (standard) or `xs` (dense rows,
  toolbars, cards).
- `ActionIcon` variant: none (subtle), `default` (beside secondary buttons), `filled`
  (primary icon action). Size: none (`lg`), `md` (dense), `xl` (44px touch target),
  `xs` (inline in text, inputs, or badges). Always give it an `aria-label`.
- Toggle buttons switch between `filled` (selected) and `default`.
- One primary (filled) button per group; the others are `default` or `subtle`.

Failed reads keep using `RequestError` (built on `StatusAlert`) and empty results keep
using `Empty`; page titles keep using `PageHeader`. The kit's contract tests live in
`web/src/components/ui/ui.test.ts`.

## WCAG 2.1 AA baseline

- Use semantic landmarks and one visible `h1`. Keep heading levels sequential.
- Every control needs an accessible name, keyboard operation, a visible focus state,
  and an adequate target. Use live regions for asynchronous result counts/statuses.
- Dialogs need a programmatic title, focus trap, Escape/close behavior, scroll lock,
  and focus restoration. Avoid nested banner/main landmarks inside dialogs.
- Error states must be textual, not color-only. Decorative icons/images use
  `aria-hidden`; informative screenshots have concise meaningful alt text.
- Preserve text contrast (4.5:1 for ordinary text) and UI-boundary contrast (3:1).
  Test configured accent colors through the existing contrast-safe theme tokens.
- Respect `prefers-reduced-motion`; never make animation necessary to understand or
  operate a feature.

## Responsive and visual fit

- Validate at 320x568, 390x844, tablet, desktop, and relevant wide/ultrawide sizes.
- Avoid horizontal page overflow, clipped labels, icon-induced layout shifts, and
  fixed widths that crowd localized text. Prefer compact, wrapping toolbars.
- The mobile bottom dock must not hide the final reachable content. Scroll regions
  need keyboard access and an accessible name.
- Match the platform’s dense competition-workspace theme; do not introduce a separate
  visual language for one page.

## Frontend evidence

Run at minimum:

```sh
cd web
pnpm check
pnpm lint:check
pnpm test
pnpm build
```

For changed pages/dialogs, run `tests/visual/audit.mjs` at desktop and mobile/compact,
inspect its screenshots, and require zero relevant Axe violations, overflow, unnamed
controls, heading skips, and runtime errors. Add a pure/source regression test under
`web/src/**/*.test.ts` when DOM infrastructure is unnecessary.
