---
name: rsctf-engineering
description: Navigate RSCTF features, cheat detection, configuration, and operations; implement and verify Rust or React changes and releases.
---

# RSCTF engineering

Follow the repository rules in [AGENTS.md](../../../AGENTS.md). Start with the
[application map](references/application-map.md) to locate the feature. Inspect its
implementation and tests on the current branch before changing behavior.
Use its configuration index for YAML, installation, scoring, and operator guides.

| Task | Read |
| --- | --- |
| React pages, components, hooks, identity, or browser cache | [UI/UX standard](../../../docs/reference/ui-ux.md), [frontend owners](references/frontend-map.md) and [UI quality](references/frontend-quality.md) |
| Axum routes, services, SQL, migrations, or wire contracts | [Backend owners](references/backend-map.md) and [architecture and data](references/architecture-data.md) |
| Authorization, sessions, or cross-team visibility | [Backend owners](references/backend-map.md), [architecture and data](references/architecture-data.md), and [policy and regression index](references/security-boundaries.md) |
| Cheat detection, identity, honeypots, evidence, AI disclosures, or event security | [Cheat-detection map](references/cheat-detection-map.md) and [policy boundaries](references/security-boundaries.md) |
| `/metrics`, health, logs, or operational monitoring | [Runtime owners](references/runtime-map.md) and [monitoring guide](../../../docs/deploy/monitoring.md) |
| Runtime roles, containers, agents, VPN, or storage | [Runtime owners](references/runtime-map.md) |
| A&D patching, source history, or worker flag delivery | [A&D patch and delivery map](references/ad-patch-map.md) |
| Polled reads, resource usage, or performance claims | [Load and performance](references/performance-load.md) |
| Worktree integration or build scheduling | [Fast development](references/fast-development.md) |
| Tests, CI, release, or deployment | [Checks and commands](references/checks-map.md) and [verification and release](references/verification-release.md) |

Read each applicable reference, including both layers of a cross-layer change.
Identify the expected behavior and trust boundary, then reproduce it at the layer
that owns it. Run focused regressions through the bounded wrappers before the
broader gates. Report what ran and any limits on the evidence.

When an owner or verification entry point moves, update its map. Run both
navigation checks from the repository root. For detection changes, also reconcile
the capability inventory, evidence producer, scoring behavior, and reviewer UI;
a configured rule name alone does not establish an active detector.

```sh
node --test .agents/skills/rsctf-engineering/scripts/check-navigation.test.mjs
node .agents/skills/rsctf-engineering/scripts/check-navigation.mjs
```
