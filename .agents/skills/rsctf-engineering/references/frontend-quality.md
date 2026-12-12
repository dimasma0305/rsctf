# Frontend quality and accessibility

The [UI/UX standard](../../../../docs/reference/ui-ux.md) is the source of
truth for visual design, control behavior and acceptance criteria. Update
design decisions there. This guide identifies implementation and test owners.

## Shared UI primitives

Apply the [frontend rules](../../../../AGENTS.md#frontend-rules). Inspect a neighboring
player or admin workflow before adding a control. Check the [shared components](../../../../web/src/components/ui/)
for `SearchInput`, `SectionCard`, `Metric`, `StatusAlert`, and `LoadingState`.
Use `RequestError` for failed reads, `Empty` for empty results, and `PageHeader` for page titles.

Use Mantine `Button` and `ActionIcon` with the [button scale](../../../../web/src/components/ui/buttonScale.ts).
Choose the [action color by its meaning](../../../../docs/reference/ui-ux.md#intuitive-coloring).
Reuse `ACTION_COLORS` and the shared theme tokens. The [control standard fixture](../../../../web/e2e/control-standard.spec.mjs)
covers **Extend** and **Destroy** under a red event accent in both schemes.
Keep one primary action per task, label icon buttons, and group occasional actions
when space is tight. Check the [button hierarchy tests](../../../../web/src/components/ui/buttonScale.test.ts)
and [shared component contracts](../../../../web/src/components/ui/ui.test.ts) when a shared behavior changes.

Derive options and permissions shown to the viewer from `/api/config` and game DTOs.
Enforce permissions on the server. Reuse viewer-scoped SWR keys and update the
owning cache after writes. Explain what a status affects and what the viewer can do.
Use an accessible disclosure for details.

## Frontend evidence

Apply the [interface review checklist](../../../../docs/reference/ui-ux.md#implementation-and-review).
Run the [bounded frontend checks](checks-map.md#frontend-and-browser-commands).
Exercise changed screens with keyboard input at desktop and compact sizes. Inspect
the screenshots and Axe results for overflow, unnamed controls, skipped headings,
and runtime errors. For shared controls, exercise representative player and admin
callers. The [layout scan](../../../../tests/visual/full-layout-scan.mjs) and
[interaction suite](../../../../web/e2e/interaction-map.spec.mjs) cover cross-page regressions.
