# Full-page visual audit

## Participant Toolkit and patch feedback

`scripts/bounded-frontend.sh exec node ../tests/visual/connection-tools.mjs`
checks desktop navbar and mobile/header Connection tools at 1440, 390 and 320 px.
A&D/KotH target guidance must appear with API tunnel proof disabled; ordinary
events omit it unless proof is enabled. It checks WSRX settings, keyboard use,
Axe, and reuse of the existing game read. `RSCTF_CONNECTION_BUILD` selects a
saved build; `RSCTF_CONNECTION_OUTPUT` selects screenshots/report output.
`--baseline` records the old notice behavior without candidate assertions.

After building, run `scripts/bounded-frontend.sh exec node ../tests/visual/participant-playtest.mjs`.
This isolated fixture checks event navigation at 320, 390 and 1440 px, mobile
arena controls, token-dialog keyboard focus/Axe, copied submission JSON, and
ZIP-only/WireGuard guidance. It makes no production requests.
Screenshots and the report are written to `visual-audit-output/participant-playtest/after`.
Use `--baseline` with `RSCTF_PARTICIPANT_BUILD` pointing to an unchanged build
and `RSCTF_PARTICIPANT_OUTPUT` to capture comparable before screenshots.

`scripts/bounded-frontend.sh exec playwright test ad-patch-starter.spec.mjs`
covers immediately visible queued, building, verifying, ready and failed builds
after saving, plus failure recovery when history refresh fails. These browser
fixtures validate UI behavior, not a real worker or deployment.

## Navigation layout shifts

Run `scripts/bounded-frontend.sh exec node ../tests/visual/navigation-layout.mjs`
after building the frontend. This self-contained, read-only fixture covers event
discovery, landing, challenges, scoreboard, live arena, Back/Forward, and desktop admin routes
at 320, 390, 1024, 1600, 1920, and 3440px. Cache/prefetch are disabled; navigation assets are
delayed 800ms and API responses 1200ms. It captures every animation frame for four
seconds (eight for arena navigation), requires the destination to render, and records actual `layout-shift`
entries with source nodes and old/new rectangles.

The gate requires per-navigation CLS and an input-inclusive diagnostic session
score <= 0.02, plus <= 1px movement for the shared shell and already-painted
destination controls. Standard CLS excludes shifts within 500ms of user input;
the diagnostic and geometry checks intentionally include them. These are fixture
budgets, not a production Core Web Vitals score. Intentional differences between
page contents are allowed; delayed movement after painting is checked separately.
A real click that deliberately moves fixture content must fail the diagnostic
while standard CLS remains zero, preventing a silent or unsupported observer from
passing. Pure metric/window tests run in the normal frontend test suite.
The suite also fails both initial arena reads, checks that the recovery notice
remains visible without cached event data, and verifies automatic recovery.

Screenshots and JSON entries/frames are saved under
`visual-audit-output/navigation-layout/` and uploaded by CI on failure. Unknown
fixture requests, missing destination data, runtime errors, Axe violations,
shell disappearance and horizontal overflow fail
the test. No application mutation or external API call is allowed.

`full-layout-scan.mjs` discovers every page route from `web/src/pages` and checks
cold loading at 1920, 1440, 390, and 320px. It opens and closes each distinct
rendered semantic popup trigger, page search, explicit profile/team/event
creation dialogs, and the desktop scoreboard bonus tooltip. It measures background geometry throughout the interaction,
popup geometry after the 300ms entrance animation, input-inclusive shifts,
scroll retention, dialog scroll locking, focus restoration, and dialog Axe checks.
Unknown API reads, attempted writes, error fallbacks, and unexpected redirects fail.

Run `node tests/visual/full-layout-scan.mjs` after building. CI runs one viewport
per required matrix job and retains screenshots, per-route JSON, and the inventory.
`RSCTF_FULL_LAYOUT_VIEWPORTS`, `RSCTF_FULL_LAYOUT_ROUTE`, and
`RSCTF_FULL_LAYOUT_OUTPUT` narrow diagnostic runs. `RSCTF_FULL_LAYOUT_POPUPS=0`
is a loading-only diagnostic; its report explicitly marks popups as disabled.
Populated fixtures cover common flows; other known GET endpoints use generated
empty-state DTOs and are listed in `emptyReads`. This is route and representative
surface coverage, not every permission, populated state, tooltip, or user journey.
Retired Fetch interception handles are recorded separately: the browser can
cancel a request before emitting a Network cancellation event. Other CDP errors
fail, and commands time out if a renderer stops responding.
Existing dedicated interaction and backend suites remain necessary.

`layout-stability.mjs` serves the built frontend with isolated API fixtures. It
delays challenge and round reads, then drives actual polling through deadline,
flag-delivery failure, and recovery states at 320, 390, 768, and 1600px. The
challenge toolbar, round strip, and toolkit controls must move no more than 1px.
Expanded notices keep a bounded scroll region; keyboard and Axe checks cover it.
Run `scripts/bounded-frontend.sh exec node ../tests/visual/layout-stability.mjs`.
Evidence is saved in `visual-audit-output/layout-stability/`; no real API writes occur.

For the arena's spherical coastline regression, run the independent SVG/ray oracle:

```sh
scripts/bounded-frontend.sh exec bash -c 'cd .. && exec node tests/visual/arena-surface.mjs'
```

It checks concave countries at 24 yaw angles and three pitches against spherical
point containment, including points close to the globe's limb. A retained
straight-chord negative control must fail. It uses an isolated blank browser,
requires no server or credentials, and saves its report under
`visual-audit-output/settlement-surface-proof/`.

The visual audit renders every React page component at ultrawide (3440×1440),
wide desktop (1920×1080), desktop (1440×1100), notebook (1366×768), laptop
(1024×768), tablet (768×1024), mobile (390×844), and compact mobile (320×568)
sizes. For every render it saves the actual viewport plus an expanded
full-content screenshot that opens nested vertical scroll regions. It runs axe,
checks responsive overflow, viewport escapes, declared section spacing and row
limits, heading structure, control names and target spacing, and records browser
exceptions and HTTP 5xx responses.

Generated artifacts live in `/visual-audit-output` and are excluded from Git and
the Docker build context.

## Refined content pages

The About, Posts, Guide, and event Readiness pages share a compact, content-first
layout. Their existing browser harnesses include regressions against oversized
headings, decorative feed cards, and an oversized walkthrough banner.

For the full-content audit, start the preview on `127.0.0.1:63017` and run
`node tests/visual/refined-pages-fixtures.mjs --serve` in a separate terminal.
This loopback fixture server blocks writes and never forwards API or hub calls.

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:63018 \
RSCTF_VISUAL_ADMIN_JWT=local-fixture-not-a-credential \
RSCTF_VISUAL_GAME_ID=19 \
scripts/bounded-frontend.sh exec node ../tests/visual/audit.mjs \
  --page =about --page =posts--index --page =guide--index \
  --page =admin--games--game--readiness \
  --viewport desktop --viewport tablet --viewport mobile --viewport compact
```

These are rendering/interaction fixtures, not evidence of backend permissions or
runtime health. Stop the fixture server and preview when finished.

## Home, event catalog, and admin dashboard

`overview-pages.mjs` checks the content-first Home feed, compact event filters,
and Dashboard totals. Start the loopback preview on port 63017, then run:

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/overview-pages.mjs
```

It covers 320px through 1920px, Indonesian/light mode, reduced motion, keyboard
navigation, search/clear/membership filters, dashboard refresh and activity tabs,
empty/loading/error/retry states, charts, and guest controls. Layout regressions
require useful content near the top and mobile totals above the bottom dock.
Posterless event cards must retain distinct colors in both themes, preserve their
color after filtering, and keep opaque high-contrast ID labels.
All API/hub traffic is intercepted, and every mutation is blocked. This is not a
backend authorization test. The onboarding guide is disabled in these fixtures;
its dedicated guide harness tests onboarding separately.
Theme and guide setup run only in the selected origin's top-level document, never
inside child or opaque sandbox frames. Font loading and keyboard focus must settle
before inspection; application runtime exceptions still fail the audit.

`RSCTF_OVERVIEW_TARGET=https://intechfest.1pc.tf` or `https://tcp.1pc.tf` tests
released frontend assets with the same isolated data. `RSCTF_OVERVIEW_OUTPUT`
sets the evidence directory (default `visual-audit-output/overview-local/`).

For full-content screenshots and layout checks, run
`node tests/visual/overview-pages-fixtures.mjs --serve` on loopback port 63018:

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:63018 \
RSCTF_VISUAL_ADMIN_JWT=local-fixture-not-a-credential \
scripts/bounded-frontend.sh exec node ../tests/visual/audit.mjs \
  --page =index --page =games--index --page =admin--dashboard \
  --viewport desktop --viewport tablet --viewport mobile --viewport compact
```

Stop the fixture server and preview afterward. Never supply a real credential
to the fixture server.

## Challenge card hash links

`node tests/visual/challenge-links.mjs` checks the built client at
`http://127.0.0.1:18080`: catalog and event card/list links, keyboard activation,
focus restoration, copy/reload, Back/Forward, filtered and off-page challenges,
unavailable/failed links, late responses after close, and login return URLs.
It runs Axe and overflow checks at 320, 390, 768, 1440, and 1920 pixels.
All API/hub traffic uses invented fixtures; writes are blocked. Backend access
boundaries are tested separately against PostgreSQL in `catalog_tests.rs`.

Set `RSCTF_CHALLENGE_LINK_TARGET=https://tcp.1pc.tf` to check released assets and
`RSCTF_CHALLENGE_LINK_OUTPUT` to select the evidence directory. For the general
full-content audit, run `node tests/visual/challenge-links-fixtures.mjs --serve`,
then:

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:63019 \
RSCTF_VISUAL_PLAYER_JWT=local-fixture-not-a-credential \
RSCTF_VISUAL_GAME_ID=901 \
scripts/bounded-frontend.sh exec node ../tests/visual/audit.mjs \
  --page =challenges--index --page =games--game--challenges \
  --viewport desktop --viewport compact
```

Stop the fixture proxy after the audit. Never supply it with real credentials.

## Section and tab hash links

`node tests/visual/url-navigation.mjs` checks hash-backed sections, tabs, and
challenge views, with legacy query bookmarks retained for compatibility. Examples
include `#section=abnormal-solves`, `#tab=stats`, and
`#snapshot=2&snapshotTab=history`. Existing challenge title-slug fragments can
coexist with tabs, such as `#9001-Ret2win&category=Pwn&view=list`.

The read-only fixtures cover reload, Back/Forward, keyboard navigation, preserving
unsaved settings/profile/event drafts, nested snapshot/card selection, login
return links, and retaining the anti-cheat report's existing request owner.
Set `RSCTF_URL_NAV_TARGET` to the released origin and `RSCTF_URL_NAV_OUTPUT` to
select the evidence directory. No form drafts or credentials are put in URLs.

## Event readiness fixtures

Start a frontend preview on `127.0.0.1:63017`, then run from the repository root:

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/event-readiness.mjs
```

The harness checks the saved-configuration checklist, attention-first ordering,
manual refresh, cached-data warnings, permission revocation, empty events, and
action links. It covers desktop, 320px, Indonesian/light mode, reduced motion,
keyboard activation, touch targets, Axe, and browser errors. Every API/hub request
is intercepted; all writes are rejected by the fixtures. This does not test real
checker health, team acceptance, backend authorization, or network connectivity.

Use `RSCTF_READINESS_TARGET=https://tcp.1pc.tf` or
`https://intechfest.1pc.tf` to check released frontend assets against the same
isolated fixtures. Reports and screenshots go to
`visual-audit-output/event-readiness/`; `RSCTF_READINESS_OUTPUT` overrides it.

## Required context

Dynamic routes need one existing game, challenge, and post. Protected routes
need short-lived admin and participant JWTs. Prefer token files so credentials
never appear in shell history or the process list:

```sh
export RSCTF_VISUAL_TARGET=https://ctf.example
export RSCTF_VISUAL_GAME_ID=67
export RSCTF_VISUAL_CHALLENGE_ID=326
export RSCTF_VISUAL_POST_ID=ffac23df
export RSCTF_VISUAL_ADMIN_JWT_FILE=/run/secrets/rsctf-visual-admin.jwt
export RSCTF_VISUAL_PLAYER_JWT_FILE=/run/secrets/rsctf-visual-player.jwt
pnpm --dir web visual:audit
```

Set `CHROME_BIN` when Chrome or Chromium is not on `PATH`.

Useful filters:

```sh
pnpm --dir web visual:audit --list
pnpm --dir web visual:audit --page admin--builds
pnpm --dir web visual:audit --shard 1/2
pnpm --dir web visual:audit --shard 2/2
pnpm --dir web visual:audit --viewport ultrawide --viewport wide
pnpm --dir web visual:audit --viewport notebook --viewport laptop --viewport tablet
pnpm --dir web visual:audit --desktop-only
pnpm --dir web visual:audit --mobile-only
```

Route shards are deterministic, contiguous slices of the filtered route
catalog. They are useful when a browser runner has a short process timeout;
running every shard covers each selected route exactly once.

The audit exits non-zero for accessibility, responsive-layout, browser-runtime,
server-5xx, screenshot truncation, and route-rendering failures. Review
`report.md`, `report.json`, and `gallery.html` together: automated checks catch
structural regressions while the paired viewport/full-content gallery is the
operator's visual review surface.

## Local workspace rework fixtures

`workspace-rework.mjs` exercises the shared player/admin shell without accounts
or event mutations. Start a separate frontend preview on `127.0.0.1:63017`, then
run from the repository root:

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/workspace-rework.mjs
```

`RSCTF_WORKSPACE_PREVIEW` can select another loopback preview URL. The harness
intercepts API requests in Chromium, serves invented event/team data, and blocks
mutations. It is a layout and interaction test, **not** backend authorization,
scoring, upload delivery, or realtime integration evidence.

Coverage includes dashboard, event administration, users, settings, teams,
profile, challenge browsing, and scoreboard layouts; quick-navigation search
and focus restoration; settings keyboard navigation; challenge search/reset;
and the writeup dialog. It checks 320px through 1920px layouts, Indonesian copy,
light mode, and reduced motion. Screenshots and Axe/overflow/runtime findings
are saved under `visual-audit-output/rework-workspaces/`. The public-route audit
above remains necessary against the same candidate.

## Competition globe and list fixtures

### Public conquest arena

Measure impact rendering on a local production build with
`node tests/visual/arena-impact-performance.mjs web/build` from the repository root.
The benchmark delivers 100 public capture events at 80 ms intervals in an eight-team
arena and reports frame intervals, FPS and the active renderer. Append `--software`
to exercise the Canvas fallback. Use the same Chromium, host and viewport for each comparison.

`attack-arena.mjs` verifies `/games/901/attack` using read-only invented public
snapshots and a local WebSocket fixture. Run it from the repository root:

```sh
scripts/bounded-frontend.sh exec bash -c 'cd .. && exec node tests/visual/attack-arena.mjs'
```

It covers 49 teams, shared navigation/theme, the rotating 3D world, challenge
islands, accepted-solve presentation, mouse/touch/keyboard rotation, far-side
selection, hash bookmarks, theater mode, reduced motion, live reconnect/recovery,
and preview freeze/end. It checks Axe, overflow and runtime errors from 320px to
1920px, including the managed red accent in light mode. Results go to
`visual-audit-output/attack-arena/` by default.

The arena composes `WithNavBar` and `PageHeader`; its isolated renderer inherits
the application theme. The camera projects the ocean, raised island coasts,
teams and hills in the same coordinate system. Locations are fictional. A
Jeopardy island can have multiple accepted solvers; first-solve color is not
exclusive ownership. The public snapshot remains authoritative, frozen feed
updates cannot change an island, and ambiguous challenge titles await a poll.
No scoring, authorization, endpoint or polling cadence changes are introduced.

For the full-page audit, run `node tests/visual/attack-arena-fixtures.mjs --serve`
alongside the preview, then target `http://127.0.0.1:63020` with game ID `901`.
Add `--live-only` to reproduce an event with one A&D service, two KotH hills,
and no Jeopardy challenges. Every challenge must have land, while service/holder
details and filters must retain the correct mode semantics.

`event-navigation.mjs` also verifies keyboard expansion of competition notices,
their event-wide scope and next action, toolkit opening, and the absence of a
duplicate Attack Feed link in the team menu. Notices reuse the route's state read.
It also captures active notices and scoreboard pagination in light/dark themes at
desktop, mobile, and 320px, including keyboard paging and disabled boundary controls.

### Challenge workspace

`competition-workspace.mjs` uses the same isolated loopback preview and intercepts
all API calls. Its 100-challenge fixture covers category clustering, bounded globe
pages, keyboard selection, search/reset, persistent Globe/List/Cards preferences,
the desktop detail panel, and mobile dialogs. It also checks that an inaccessible
event and an unowned URL hash cannot issue a challenge-detail read. These are
client behavior checks, not a replacement for backend authorization tests.

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/competition-workspace.mjs
```

Screenshots and the request/Axe/overflow report are written to
`visual-audit-output/competition/`. The globe draws only after interaction or a
theme change; it does not own a poll, idle animation loop, or score calculation.
Both desktop views reuse the existing challenge actions and their access gates.

Cards are the default unless a player has saved another view. The harness also
checks multi-word/category search, clear-search focus, shared card/list sorting,
rejected attempts under the unsolved filter, and compact practice-event headers.
`RSCTF_WORKSPACE_PREVIEW=https://tcp.1pc.tf` checks the published assets with the
same browser-intercepted fixtures; no real player data or writes are used.

For the standard full-page audit, start
`node tests/visual/competition-fixtures.mjs --serve` alongside the preview. It
serves a practice event on loopback port 63018 and blocks every API mutation:

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:63018 \
RSCTF_VISUAL_PLAYER_JWT=local-fixture-not-a-credential \
RSCTF_VISUAL_GAME_ID=901 \
scripts/bounded-frontend.sh exec node ../tests/visual/audit.mjs \
  --page =/games/901/challenges --viewport desktop --viewport mobile --viewport compact \
  --output visual-audit-output/challenge-full
```

Stop both temporary servers afterward. Never supply real credentials to fixtures.

## Repository and build administration fixtures

With a frontend preview on `127.0.0.1:63017`, run:

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/admin-operations.mjs
```

This checks repository cards, pagination, add/history dialogs, build search and
status filters, build details without a log, image inventory, and loading/error/
empty/active states. It covers 320px through 1920px, Indonesian copy, light mode,
reduced motion, keyboard controls, Axe, overflow, and browser exceptions. All API
requests are intercepted; repository scans, builds, upstream pushes, and deletes
are blocked. This is UI evidence, not backend or build-worker integration evidence.

Artifacts go to `visual-audit-output/admin-ops-local/`. `RSCTF_ADMIN_OPS_OUTPUT`
overrides that path. `RSCTF_ADMIN_OPS_TARGET=https://intechfest.1pc.tf` checks the
deployed preview's assets with the same isolated API fixtures.

For the standard full-content audit, run
`node tests/visual/admin-operations-fixtures.mjs --serve` in a separate terminal.
It binds only to `127.0.0.1:63018`, serves invented read-only admin data, and forwards
static asset reads to port 63017. Then run:

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:63018 \
RSCTF_VISUAL_ADMIN_JWT=local-fixture-not-a-credential \
scripts/bounded-frontend.sh exec node ../tests/visual/audit.mjs \
  --page =admin--repo-bindings --page =admin--builds \
  --viewport desktop --viewport tablet --viewport mobile --viewport compact
```

Stop the fixture server and preview when finished. Never use a real credential
for the fixture server.

## A&D / KotH operator console

`ad-operations.mjs` checks both modes of `/admin/games/19/adops` against invented,
browser-intercepted data. It covers responsive/light/Indonesian views, local team
and challenge/status filters, BYOC action visibility, hidden flags, keyboard grid
scrolling, snapshot inspection, cancelled resets, and loading/error/event timing
states. No reset, scoring change, shell session, verdict override, or credential
mutation is allowed.

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/ad-operations.mjs
```

Use the loopback preview on port 63017 as above. For the standard full-page audit,
`node tests/visual/ad-operations-fixtures.mjs --serve` supplies the same read-only
fixtures on port 63018; select `/admin/games/19/adops` with game ID 19. Stop the
temporary servers afterward. `RSCTF_AD_OPS_TARGET=https://intechfest.1pc.tf` and
`--screens-only` validate deployed assets without contacting the real admin API.
`RSCTF_AD_OPS_OUTPUT` overrides the default `visual-audit-output/ad-ops-local/`.
This does not replace backend authorization, checker, lifecycle, or load tests.

## Administration navigation

`admin-navigation.mjs` exercises the shared admin shell, grouped event sections,
challenge/flags switching, settings deep links, browser Back, retained settings
drafts, keyboard page search, manager navigation, and the admin mobile dock.
All API traffic is intercepted with invented read-only fixtures, including when
the target is the deployed Intechfest preview. No admin mutation is allowed.

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/admin-navigation.mjs
```

Use the loopback preview on port 63017. For the standard full-page audit,
`node tests/visual/admin-navigation-fixtures.mjs --serve` provides a read-only
proxy on port 63018. Stop both temporary services after testing. Never supply a
real credential to the fixture proxy.

`--interactions-only` shortens the local feedback loop; the final run must include
all layouts. `RSCTF_ADMIN_NAV_TARGET=https://intechfest.1pc.tf` with `--screens-only`
checks deployed rendering. Set `RSCTF_ADMIN_NAV_OUTPUT` for a separate output
directory. These checks do not certify backend authorization or admin operations.

## Responsive design and recovery

`design-ux.mjs` owns a temporary loopback server for the production client and
intercepts every API request with invented data. It checks Dashboard, Settings,
Users, Home, Events, and Challenges at four viewport sizes, plus all eleven
locales at 320px. Coverage includes initial/stale failures and Retry, draft and
revision preservation, action confirmation/focus/idempotency, saved view
preferences, bounded posters, manager navigation, overflow, and Axe checks.

```sh
scripts/bounded-frontend.sh exec node ../tests/visual/design-ux.mjs
```

Use `RSCTF_DESIGN_OUTPUT` for another diagnostics directory, or
`RSCTF_DESIGN_CASE` to run cases whose names contain a given substring.
`RSCTF_DESIGN_BUILD_ROOT=/path/to/older/web/build` with `--baseline` replays the
initial failure and layout regressions against an older production build.
Fixtures never contact the real service or certify backend authorization.

## Playwright route and interaction inventory

The required `interaction-scan` CI jobs discover every route from `route-catalog.mjs`
and run the production build at desktop and 320px. Existing four-viewport layout
scans and navigation regressions remain required. This is a separate discovery
and open/close layer, not a replacement for behavioral or mutation tests.

```sh
scripts/bounded-frontend.sh exec playwright install chromium
scripts/bounded-frontend.sh build
scripts/bounded-frontend.sh test:interactions
# Interactive local debugging, or one route:
scripts/bounded-frontend.sh test:interactions:ui
scripts/bounded-frontend.sh test:interactions --project=compact --grep '/games/901/scoreboard'
scripts/bounded-frontend.sh exec playwright show-report ../visual-audit-output/interactions/playwright
```

`CHROME_BIN` optionally selects an installed Chromium for local runs. CI installs
the browser pinned by the Playwright lockfile. No real backend or credentials are
used: requests outside the owned loopback origin are blocked, unknown fixture reads
fail, and writes are rejected. WebSockets are local fixture stubs.

Artifacts under `visual-audit-output/interactions/` include `inventory.md`,
`inventory.json`, a searchable `inventory.html`, per-route JSON, the Playwright HTML report, and failure screenshots
and traces. The CI summary links the counts to each route and viewport. Partial
local `--grep` runs report their actual scanned route count; they are not full scans.

The source inventory parses TSX with TypeScript, records candidate file/line/tag/event
signals (including imperative `onclick`/`addEventListener` wiring), and follows
imports/aliases from each route and the global App providers.
Runtime discovery uses `dom-accessibility-api` for accessible names/roles and maps
native controls, ARIA controls, custom click handlers, pointer targets, focusable
elements and open shadow roots. Repeated controls are retained separately. Hidden
and disabled controls stay in the inventory. Inputs' values and arbitrary HTML are
not collected.

Semantic popup/disclosure triggers receive real Playwright pointer clicks. Each
opened state is scanned, its geometry checked when a popup exists, and its closing
state asserted. A probe is marked exercised only when an expanded state was observed
and closed. Nested items, forms, destructive actions, downloads and external links
are inventoried with an explicit untested reason, not indiscriminately clicked.
Add explicit fixture-backed scenarios when testing those behaviors.

This does **not** promise every role, locale, feature flag, dataset, nested popup,
canvas hit target, closed shadow tree, iframe or error state. Source candidates do
not prove rendering; rendered controls do not prove behavior. Contract-generated
empty fixture reads are included in reports so missing populated states are visible.
New routes enter the suite automatically; failed/missing inventories, browser errors,
unknown reads, writes, unexpected navigation or asserted popup/layout failures block CI.

## AI chat links

`ai-chat-links.mjs` renders the solved-challenge AI chat section, the admin
provider registry (**Settings → AI links**), and the monitor list against
loopback fixtures at desktop, 320 px, and a light-theme phone layout. It
requires zero Axe violations, overflow, and browser exceptions, proves a King of
the Hill challenge never offers the section, and checks the save request body.
Built-in provider patterns come from `src/services/ai_chat_links.rs`, so the
browser matcher and the server cannot drift.

```sh
RSCTF_AI_CHAT_TARGET=http://127.0.0.1:63017 node tests/visual/ai-chat-links.mjs
# also refresh the README/docs screenshots
RSCTF_AI_CHAT_PUBLISH=1 node tests/visual/ai-chat-links.mjs
```
