# Frontend quality and accessibility

## Shared UI primitives

Apply the [frontend rules](../../../../AGENTS.md#frontend-rules). Inspect a neighboring
player or admin workflow before adding a control. Check the [shared components](../../../../web/src/components/ui/)
for `SearchInput`, `SectionCard`, `Metric`, `StatusAlert`, and `LoadingState`.
Use `RequestError` for failed reads, `Empty` for empty results, and `PageHeader` for page titles.

Use Mantine `Button` and `ActionIcon` with the [button scale](../../../../web/src/components/ui/buttonScale.ts).
Keep one primary action per task, label icon buttons, and group occasional actions
when space is tight. Check the [button hierarchy tests](../../../../web/src/components/ui/buttonScale.test.ts)
and [shared component contracts](../../../../web/src/components/ui/ui.test.ts) when a shared behavior changes.

Derive options and permissions shown to the viewer from `/api/config` and game DTOs.
Enforce permissions on the server. Reuse viewer-scoped SWR keys and update the
owning cache after writes. Explain what a status affects and what the viewer can do.
Use an accessible disclosure for details.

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

Run the [bounded frontend checks](checks-map.md#frontend-and-browser-commands).
Exercise changed screens with keyboard input at desktop and compact sizes. Inspect
the screenshots and Axe results for overflow, unnamed controls, skipped headings,
and runtime errors. For shared controls, exercise representative player and admin
callers. The [layout scan](../../../../tests/visual/full-layout-scan.mjs) and
[interaction suite](../../../../web/e2e/interaction-map.spec.mjs) cover cross-page regressions.
