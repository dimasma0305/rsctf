# rsctf agent entry point

rsctf is a Rust CTF platform with an Axum backend and a React/Vite client in
`web/`. Keep public APIs stable unless the request changes them, and put
behavior in the layer that owns it. The rules below are mandatory for new work
and for the code it changes.

## Documentation authority and permission

The [RSCTF documentation](docs/) is the source of truth for intended product
behavior. Read the relevant pages before changing code. If the implementation
differs, flag the discrepancy and follow the documented behavior when fixing it.

Get explicit permission from the user before creating, editing, moving,
renaming, deleting or regenerating any file under `docs/`. A direct request
for a specific documentation change authorizes that change only. A request
to implement, test or release code alone does not authorize documentation
changes. If another documentation change is needed, describe it and wait for
approval before making it.

## Mandatory engineering workflow

For any implementation, debugging, review, optimization, test-harness, release, or
deployment work, read `.agents/skills/rsctf-engineering/SKILL.md` completely and follow
its routing table. Read every reference it selects before editing. The skill
explains how to apply the architecture, raw-SQL, wire-format, accessibility,
performance, verification, and release requirements.

For fast navigation, begin with the skill's
[application map](.agents/skills/rsctf-engineering/references/application-map.md).
It connects features and symptoms to frontend/backend owners, runtime roles, and
focused checks. Update the relevant map when those entry points change.

A request to explain, diagnose, or review is read-only unless it also asks for changes.

## Fast non-negotiables

- Apply SOLID, DRY, KISS, and YAGNI as practical design tests. Prefer the smallest
  cohesive change; do not add abstraction or configuration for hypothetical work.
- Preserve unrelated dirty-worktree changes. Use `rg`/`rg --files` for discovery and
  `apply_patch` for manual edits.
- No `.rs` file may exceed approximately 1000 lines. Split large modules by cohesive
  responsibility while preserving public re-exports.
- Player, admin, and edit controllers remain folder modules under
  `controllers/{game,admin,edit}/`; `server.rs` merges only their top-level routers.
  Attack-Defense/KotH code belongs under cohesive `ad/` or `koth/` domains, never new
  top-level `ad_*` modules.
- New database access uses bound raw `sqlx` through the existing `PgPool`, not new
  SeaORM query code. Upserts are atomic `ON CONFLICT` operations backed by a unique
  index. Never read-check-then-insert.
- Schema changes use a new registered, idempotent forward migration. Never edit a
  shipped migration.
- Use camelCase wire DTOs, string enum names with the established numeric
  exceptions, and Unix-millisecond timestamps. Follow each endpoint's existing
  success response contract.
- Authorization belongs on the backend. Test negative boundaries such as anonymous,
  non-member, pending/rejected, wrong division, hidden, and pre-start access.
- Hot request paths may not block Tokio, convoy on one lock, dogpile PostgreSQL, copy
  cached bodies unnecessarily, or grow Redis/storage without a bound.
- React work must match the existing theme, be keyboard and screen-reader operable,
  respect reduced motion, and work without overflow down to 320px.
- Every bug/security boundary gets a regression test. Use real PostgreSQL, container,
  worker, VPN, or browser behavior when the risk depends on it.

## Frontend rules

- Reuse three levels of UI. Build controls from Mantine and shared primitives,
  compose recurring patterns from shared components, and assemble those pieces
  in pages. Keep native buttons, inputs, selects, and tables in shared
  primitives. Use the applicable app or workspace shell and
  [PageHeader](web/src/components/PageHeader.tsx) for full pages. Reuse shared
  confirmation, table, search, empty, and error patterns.
- Use the same control for the same action across player, organizer, and admin
  screens. Use Mantine `Button` and `ActionIcon` with the shared
  [button scale](web/src/components/ui/buttonScale.ts). Reuse the
  [shared UI components](web/src/components/ui/) for search, section cards,
  metrics, loading, and status messages. When a pattern recurs, consolidate
  its actual callers and keep its appearance and behavior in one place.
- Make the next step obvious. Give each task at most one visually primary
  action. Keep common actions visible and group occasional actions in a
  labelled menu or disclosure when space is tight. Use concise action labels
  and include text only to help someone decide, act, or recover. Remove
  duplicate controls and explanations. Keep compact controls easy to tap,
  keyboard accessible, and clearly named.
- Use Mantine theme tokens, CSS modules, and the standard typography and spacing
  scales. Add any new reusable appearance as a named variant or size where the
  shared component owns its styling. Use semantic tokens for color, spacing,
  radii, and other design values.
- Give every asynchronous data view explicit loading, empty, error, and success
  states. Match skeleton geometry to the loaded layout. Use an icon and a clear
  message for empty states, plus the relevant primary action when one exists.
  Error states need a clear message and a retry action when the request can be
  retried.
- Give mutation controls a pending state that blocks duplicate submissions and
  shows progress. Use the shared toast notification helpers for success and
  error feedback.
- Keep route composition and layout in page components. Keep state, effects, and
  interactive behavior in the smallest owning component or hook. The backend
  owns authorization and business rules.
- Route backend requests through the typed [API client](web/src/Api.ts) and its
  shared helpers. Centralize auth, error parsing, and runtime response validation
  there. Use explicit types and validate untrusted payloads before rendering them.

## Backend rules

- Keep HTTP handlers limited to extracting and validating inputs, calling the
  owning service, and returning a response. Put business logic and transaction
  boundaries in services. Put SQL in the service's data-access layer. Keep
  database pools and queries out of HTTP handlers.
- Reuse Axum extractors, middleware, and authorization helpers for identity,
  sessions, roles, and validation. Inject pools, clients, and configuration
  through the existing `SharedState` (`Arc<AppState>`).
- Use `Result` and `?` for failures. Production code must contain zero
  `unwrap()` or `expect()` calls. Enforce `clippy::unwrap_used` and
  `clippy::expect_used` on new production modules. Use the shared
  [AppError](src/utils/error.rs) and preserve its HTTP status and JSON envelope.
- Use domain newtypes for distinct IDs and values across service and data-access
  boundaries. Convert database and wire primitives at their respective
  boundaries.
- Use compile-time checked SQLx queries where the build can validate them.
  Exercise every new or changed query against real PostgreSQL when it uses
  runtime SQL. Wrap multi-table mutations in an explicit SQLx transaction.
- Return explicit response DTOs that expose only contract fields. Require a
  bounded page size and cursor or limit/offset for list endpoints.
- Use async I/O on Tokio and offload blocking I/O or CPU-heavy work to
  `spawn_blocking`. Use structured `tracing` for diagnostics. Give HTTP
  requests unique correlation IDs through shared request middleware and
  propagate the ID in the request span. Keep credentials and private data out
  of logs and public errors.

## Build and completion gate

Run every local Cargo compile or test through `scripts/bounded-cargo.sh`, and every
frontend typecheck/test/build through `scripts/bounded-frontend.sh`. Never start raw
builds concurrently from separate worktrees. Both wrappers share one compile slot and
hard-cap CPU/memory on systemd hosts; Cargo also shares dependency artifacts. Focused
checks still come first, but the final gates use the wrappers too. CI may use an
equivalent stricter isolated runner.

Require zero warnings in the [CI workflow](.github/workflows/ci.yml). The
frontend gate uses `pnpm --dir web check` for strict TypeScript and
`pnpm --dir web lint:check` for Oxlint. The Rust gate uses
`cargo fmt --all -- --check` and
`cargo clippy --all-targets --all-features --locked -- -D warnings`.

`cargo build` must have zero errors and zero warnings; `cargo test` must pass. Run the
strict frontend typecheck, lint, tests, build, and relevant visual/Axe audits. Polled
reads, A&D/KotH, BYOC, or performance changes also require the fixed-rate load workflow
defined by the engineering skill.

`https://tcp.1pc.tf` is canonical production. Any completed change that can affect a
built/deployed artifact must be released and deployed as one verified immutable digest
to every applicable replica. A local build, commit, push, tag, or green workflow is not
completion. Verify exact `healthz` body `ok`, replica health/version/digest, changed
behavior, recent logs, and installer endpoints when applicable. Report explicitly when
production is not deployed and why. Prose/comments/tests that cannot affect an artifact
may skip deployment, but say so.

## Specialized safety

Follow applicable SEI CERT secure-coding rules. For safety-critical C/C++, apply the
relevant MISRA rules and do not claim compliance without formal analysis, documented
deviations, and verification evidence.

## Writing-skill routing

- Write user and organizer guides for the current behavior. Omit references to
  former settings, implementation changes, and upgrade steps from these guides.
  Put necessary migration notes in the release notes or changelog.
- An explicit AI-pattern audit or detector-facing prose cleanup uses
  `.agents/skills/avoid-ai-writing/SKILL.md`.
- An explicit `$humanizer` or natural-voice rewrite not framed as an AI-pattern audit
  uses `.agents/skills/humanizer/SKILL.md`. Do not run both unless asked.
- Academic writing uses the academic-writing workflow first; an optional
  avoid-AI-writing pass is final and minimal. Preserve citations, quotations,
  equations, technical terms, justified hedging, headings, and evidence.
- Writing edits improve quality; never guarantee detector classification.
