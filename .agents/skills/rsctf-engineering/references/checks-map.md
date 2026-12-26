# Finding and running the right checks

Read [verification-release.md](verification-release.md) for completion rules,
[performance-load.md](performance-load.md) for benchmark claims, and
[fast-development.md](fast-development.md) for worktree/build batching.
Commands below run from the repository root unless stated otherwise.

Operational readiness regressions: `ready_hills_start_without_broken_hills_and_late_repairs_cannot_join`
and `postgres_claims_are_cross_replica_host_bounded_and_lease_recoverable` require disposable PostgreSQL.
`git_storage_does_not_consume_content_budget_and_errors_identify_the_file` and
`transport_options_do_not_disable_download_budget_monitoring` cover checkout budgets.
`advertised_revision_can_be_fetched_into_new_and_existing_checkouts` uses public GitHub
to verify pinned imports and restoration of the branch used by push-on-edit.
Checkout lifecycle, crash ownership, cancellation, and PostgreSQL fences are in
`services::git_sync::git::`; include ignored PostgreSQL tests against a disposable
database. Run `one_hundred_large_zip_updates_remain_bounded -- --ignored --nocapture`
explicitly for the real 100 × 50 MiB archive regression. It compares persistent
fetch against staged replacement and writes `RSCTF_REPO_SYNC_EVIDENCE` (default:
the temporary directory's `rsctf-repository-disk-evidence.json`). Allow 7 GiB of
temporary free space; the fixture removes its source history and checkouts afterward.
The existing `ad-operations.mjs` and `admin-operations.mjs` visual fixtures include frozen hill exclusions
and policy-blocked/permanently failed repository scans.
`docker_isolated_publication_fails_before_daemon_access_without_relaxing_isolation`
guards unsupported local Docker publication. `npm run operational-readiness` in
`tests/load/` polls the affected operator reads on a disposable release server
and verifies that scoring evidence and blocked-import counters remain unchanged.

The real OAuth cookie regression uses Chromium, a disposable PostgreSQL schema,
and a local provider. Set RSCTF_TEST_DATABASE_URL to a disposable database and
CHROME_BIN if Chromium is not on PATH, then run:

```sh
scripts/bounded-cargo.sh test --lib discord_browser_accepts_session_and_removes_only_state_cookie -- --ignored --test-threads=1
```

It follows real cross-site redirects and checks the next authenticated profile
request. It does not emulate a deployed TLS reverse proxy; retain that smoke test
in the release gate. CI coverage discovers and runs this ignored database test.

## Discover the smallest meaningful check

Participant Toolkit examples and mobile navigation are covered by
[participant-playtest.mjs](../../../../tests/visual/participant-playtest.mjs).
It runs fixture-only Chromium checks at 320, 390 and 1440 px, including token
dialog Axe/focus, copied flag grammar, ZIP-only guidance, WireGuard connection
tools and mobile arena controls. `--baseline` captures the same fixture without
candidate assertions; `RSCTF_PARTICIPANT_BUILD` selects a saved build and
`RSCTF_PARTICIPANT_OUTPUT` selects its evidence directory.
The `ad-patch-starter.spec.mjs` browser tests cover visible save-to-ready and
save-to-failure progress without opening revision history. The focused Rust
`toolkit_example_body_passes_backend_flag_grammar_and_unknown_response_contract`
test validates the shared example JSON against the real backend grammar.

The [BYOC Compose regression](../../../../scripts/test-byoc-source-compose.py)
installs the generated bundle with the example repository's self-hosted service
and the current agent. The [live tunnel test](../../../../src/controllers/game/ad/byoc_live_source_tests.rs)
waits for the baseline and an in-container edit to appear in the owning
service's PostgreSQL-backed history. It checks the other team's history too.
The Compose harness verifies the read-only agent mount and discovery from a
standalone Compose download. After recreating the example container, it checks
that the patch is still present and the HTTP health endpoint answers.

The [native patch tests](../../../../src/services/ad/patches/builds/runtime_tests.rs)
exercise offline rootless BuildKit with a fixed [probe](../../../../scripts/test-native-patch-builder.c).
CI installs the scoped AppArmor profile and enforces real Docker cgroups.
The fixture uses an explicit 3072 MiB work budget and 4096 MiB memory budget
from `.github/workflows/ci.yml`; its scratch-space success and exhaustion cases
require those limits.
The native output also feeds the existing PostgreSQL and TLS registry transfer
tests, including private receipts, retention, and digest pulls.

Native VPN compatibility uses [tests/vpn-clients/](../../../../tests/vpn-clients/README.md).
The required Linux fixture gate obtains two personal teammate profiles from the
real A&D/KoTH download route and verifies their kernel peers. Windows WireGuardNT
and macOS utun jobs consume those profiles and check concurrent TCP/UDP, native DNS
and reconnects. The macOS App Store Network Extension and external NAT are outside
this gate; see the harness README for topology, local commands and limitations.

Same-origin SSH address selection is tested in
[endpoint.rs](../../../../src/services/ad/ssh/endpoint.rs). The ignored
`same_origin_ssh_kernel_regression` runs the production INPUT rules through
[a disposable network namespace](../../../../scripts/test-event-vpn-ssh.py):
old-rule timeout, configured-port reachability, and unknown/quarantined/revoked
peer rejection. The same fixture requires pending capture denial, timed live
member expiry, replacement acknowledgement and emergency revocation.
Run the library test as root with Linux NET_ADMIN/SYS_ADMIN,
Python, iproute2, iptables and ipset; CI's runtime job runs it explicitly.
It models decrypted traffic with a veth interface, not real WireGuard handshakes.

The runtime job also runs [the BYOC listener regression](../../../../src/services/byoc_tunnel/endpoint.rs)
in a fresh Linux network namespace. The first connection has no service route.
After the interface gains its address, the same process binds a reachable private listener.
The [network recovery drill](../../../../tests/load/README.md#network-recovery-drill)
keeps a PostgreSQL ownership lock during a database partition, checks exclusion
and measures process handoff. Record [external clients](../../../../docs/deploy/scaling.md#external-client-recovery)
separately on the target topology. Local process readiness cannot prove a handshake.
Run [the advisory lock takeover](../../../../src/services/ad/vpn/lease_tests.rs)
and [cursor acknowledgments](../../../../src/services/ad/vpn/coordination.rs)
serially on disposable PostgreSQL. Include the
[cancelled waiter](../../../../src/services/ad/vpn/kernel_update.rs),
[lease loss during activation](../../../../src/services/ad/vpn/firewall_atomic.rs)
and [rule drift](../../../../src/services/ad/vpn/firewall_tests.rs) unit cases.

Local Docker admission defaults and optional caps are covered by
[capacity tests](../../../../src/services/container/capacity/tests.rs): run
`test --lib services::container::capacity -- --include-ignored` against disposable
PostgreSQL. [Real Docker tests](../../../../src/services/container/real_docker_tests.rs)
use `RSCTF_REAL_DOCKER_RETRY_IMAGE` and `RSCTF_TEST_DATABASE_URL` to prove launches
beyond the former CPU budget retain individual container limits and release their
reservations. Compose validation checks consistent settings across web/control.
The isolated [proxy link tests](../../../../src/services/container/docker/proxy_links/tests.rs)
require the [disposable owner](../../../../tests/fixtures/proxy-links/compose.yml)
and the same-run binary in runtime CI. Check retained creation, rejection of
stale addresses, slot cleanup and the [fixed-rate comparison](../../../../tests/load/README.md#docker-proxy-comparison).

For the opt-in control routing mode run
[`routed_control_recovers_the_same_instance_after_lost_replies`](../../../../src/controllers/game/containers/image_repair_start_tests/routed.rs)
with `--ignored`, the real Docker fixtures above and
`RSCTF_SHARED_DOCKER_DAEMON=true` in a dedicated process. Include
[role presence](../../../../src/services/runtime_topology.rs),
[edge routing](../../../../tests/load/test/caddy-scaling.test.mjs) and
[rendered Compose permissions](../../../../scripts/validate-compose-security.sh).
Restarting application state in a test does not prove proxy cutover. Measure
that separately with isolated processes before switching traffic.

Public image validation, extensionless MIME/range responses and immediate staged
branding publication are covered by
[public_image_tests.rs](../../../../src/controllers/public_image_tests.rs).
Run `test --lib public_image -- --include-ignored --test-threads=1` through the
bounded Cargo wrapper against disposable PostgreSQL. Decoder format and size
boundaries also have unit tests in `utils::public_image`.

Simple challenge creation is covered by
[controller regressions](../../../../src/controllers/edit/challenges/simple_create_tests.rs):
authorization, rollback after failed flag insertion, concurrent retry, and disabled
creation with saved instructions/answer/points. Run its ignored test against a
disposable PostgreSQL database.

For shutdown during external work, run the
[control-job shutdown harness](../../../../tests/load/control-job-shutdown.mjs).
Its [cleanup regression](../../../../tests/load/test/control-job-shutdown.test.mjs)
preserves containers with mounts or unknown mount state and reports failed cleanup.
It uses the real control process and Docker builds/resets, with graceful and forced
exit cases. Rollout cases use durable worker state with injected observations;
they do not replace native-worker acceptance. The [load README](../../../../tests/load/README.md)
documents required isolation, injected CI expiry and the
[natural lease wait](../../../../tests/load/control-job-shutdown/lease.mjs).
Both paths require a committed retry metric. A simulated worker observation
cannot establish a native agent reconnect.
For real execution, pair the [PostgreSQL publication regression](../../../../src/services/workload_rollouts/tests/postgres.rs)
with [worker restart contracts](../../../../tests/load/test/worker-restart.test.mjs)
and the [isolated native drill](../../../../tests/load/README.md#native-worker-restart).
Require one new generation, a new worker session, no duplicate Docker creates,
no early reclaim, a single replayable receipt and exact teardown.
Keep [worker inventory phases](../../../../tests/load/test/worker-plane.test.mjs)
and [connectivity](../../../../web/e2e/admin-directory.spec.mjs) distinct.
The loopback gate checks certificate issuance before startup and the first
report. Record [LAN and NetBird](../../../../docs/deploy/workers.md#verify-enrollment-on-lan-and-netbird)
results, actual WireGuard handshakes and cleanup separately.
The focused Rust regression for a partially completed drain is in
[startup_tests.rs](../../../../src/startup_tests.rs):
`scripts/bounded-cargo.sh test --bin rsctf drain_deadline_joins_completed_tasks_once_and_cancels_remaining_work`.

For cross-game scheduling, run the [queue fairness fixture](../../../../tests/load/control-job-fairness/run.mjs)
using the [disposable setup](../../../../tests/load/README.md#control-job-fairness).
Its [model tests](../../../../tests/load/test/control-job-fairness.test.mjs) cover
admission overlap, starvation, duplicate receipts and clock drift. The measured
interval begins at durable enqueue.

The [player reset regression](../../../../src/controllers/game/ad/player_reset_tests.rs)
uses the authenticated HTTP route, PostgreSQL and Docker to check the original
starter image after an organizer rebuild, team ownership, and current-round flag delivery.
The [three-challenge regression](../../../../src/controllers/game/ad/player_finals_tests.rs)
runs under the same confined Docker and registry prerequisites as the native
ZIP test. It submits three operations to two gameplay slots, crosses the tick
while two endpoints are withdrawn and checks that the queued operation has
no effect until withdrawal. It resumes the checker pipeline and compares
projected and settled scores against the expected SLA per service.
The services use smoke images. Repeat with the
actual manifests on the isolated event before claiming finals readiness.

For backup consistency, use the
[disposable restore drill](../../../../tests/load/restore-drill.mjs) and its
[fixture](../../../../tests/load/restore-drill/seed.sql). The load README documents
its acknowledgement, PostgreSQL container and tested-binary requirements.
It restores local files and all database rows, checks score/session/downloads,
and rejects missing or corrupt objects. Check [version history](../../../../tests/load/restore-drill/history.mjs),
[cross-host locks and publication](../../../../tests/load/restore-drill/working.py)
and [fixture boundaries](../../../../tests/load/test/restore-drill.test.mjs).
The CI peer is local. Require a separate two-host run for shared-volume evidence.

For immutable sources cover [checker publication and cancellation](../../../../src/services/git_sync/tests/checker_publication.rs),
[bounded cache and deletion](../../../../src/storage/source_archives/tests.rs),
the [S3 read comparison](../../../../tests/load/README.md#source-archive-reads)
and [cross-host checker recovery](../../../../tests/load/README.md#cross-host-checker-recovery).
Keep [local peer results](../../../../src/services/git_sync/tests/object_peer.rs)
separate from two-host recovery evidence.
For captures, run `postgres_inventory_reconciles_counts_pages_and_mutations`
including [lease loss and deletion](../../../../src/services/traffic/inventory/objects/tests.rs),
the [cold recovery cases](../../../../src/services/traffic/inventory/restore/tests.rs)
and the private synthetic download in the restore drill. Include both plain
and versioned bucket evidence.

| Changed boundary | Locate / run first | Broader verification |
| --- | --- | --- |
| Rust logic or DTO | Owner's inline/sibling tests; filter by module/function | Warning-free build, default tests, all-feature Clippy |
| SQL, authorization, idempotency, leases | Owner's `*_tests.rs` and ignored PostgreSQL tests | Disposable real PostgreSQL; negative authorization, races and replay |
| Login/OAuth/session | [src/controllers/oauth_integration_tests.rs](../../../../src/controllers/oauth_integration_tests.rs), account tests; [tests/visual/account-access.mjs](../../../../tests/visual/account-access.mjs) | Real HTTP cookies/redirects plus browser login/recovery paths |
| Teams, cache retirement, canceled reads | [web/src/utils/PersistentCache.test.ts](../../../../web/src/utils/PersistentCache.test.ts), identity/cache utility tests; [tests/visual/team-access.mjs](../../../../tests/visual/team-access.mjs) | Strict frontend gate and backend membership tests |
| Layout/admin workflows/localization | [tests/visual/design-ux.mjs](../../../../tests/visual/design-ux.mjs), [tests/visual/admin-operations.mjs](../../../../tests/visual/admin-operations.mjs), [tests/visual/event-readiness.mjs](../../../../tests/visual/event-readiness.mjs) | Relevant page audit at desktop/320px, keyboard, Axe and translations |
| Audit regressions | [tests/visual/audit-regressions.mjs](../../../../tests/visual/audit-regressions.mjs), [src/services/container/real_docker_tests.rs](../../../../src/services/container/real_docker_tests.rs), [src/middlewares/privilege_authentication_pg_tests.rs](../../../../src/middlewares/privilege_authentication_pg_tests.rs), [src/hubs/close_tests.rs](../../../../src/hubs/close_tests.rs) | Custom accent contrast, keyboard scroll, populated Overall scores, scoped volume cleanup, immediate credential rotation, normal WebSocket close |
| Navigation/loading layout shifts | [navigation-layout.mjs](../../../../tests/visual/navigation-layout.mjs), [metric tests](../../../../tests/visual/layout-shift-metrics.test.mjs) | Delayed assets/API, scoreboard/arena, SPA Back/Forward, CLS plus input-inclusive score, frame geometry, Axe and negative control at 320–3440px; [layout-stability.mjs](../../../../tests/visual/layout-stability.mjs) covers live round polling |
| Every-route loading and popup scan | [full-layout-scan.mjs](../../../../tests/visual/full-layout-scan.mjs), [fixtures](../../../../tests/visual/full-layout-fixtures.mjs), [surface metrics](../../../../tests/visual/surface-layout-metrics.mjs) | Source-discovered route inventory, four required CI viewport jobs, cold-load shifts, rendered popup families, background geometry, dialog focus/scroll/Axe; reports contract-generated empty states separately |
| Route/clickable discovery and coverage gaps | [Playwright config](../../../../web/playwright.config.mjs), [interaction scan](../../../../web/e2e/interaction-map.spec.mjs), [source map](../../../../tests/visual/interaction-source-map.mjs) | `scripts/bounded-frontend.sh test:interactions`; required desktop/320px CI jobs, accessible names, hidden/disabled/custom controls, open-popup inventories, source owners, explicit unverified states, HTML report and traces |
| Scoreboard/pages/freeze | [src/controllers/game/scoreboard_page_tests.rs](../../../../src/controllers/game/scoreboard_page_tests.rs), wire/visibility tests; [tests/visual/scoreboard-page.mjs](../../../../tests/visual/scoreboard-page.mjs) | [tests/load/scoreboard-page.mjs](../../../../tests/load/scoreboard-page.mjs), canonical/full/page integrity |
| Repository YAML score curves | [score_curve_regression.rs](../../../../src/services/git_sync/tests/score_curve_regression.rs), [push-back round trips](../../../../src/services/git_sync/push_back.rs); filter `score_curve` | Real PostgreSQL `repository_update_preserves_challenge_solves_and_refreshes_content -- --ignored`: creation, omission, explicit reset, grading lock and queued Git push-back |
| Repository A&D starter ZIP | [ZIP validation](../../../../src/services/git_sync/patch_starter.rs), [starter import regression](../../../../src/services/git_sync/tests/starter_zip_regression.rs) | CLI archive validation and PostgreSQL `repository_registers_starter_from_src_and_pins_initial_image -- --ignored` cover import, rescan and image pinning |
| A&D/KotH correctness | Tests under controllers/services `ad/`, `koth/`; [tools/ad-scoring-sim/README.md](../../../../tools/ad-scoring-sim/README.md) | [Native Docker flag publication and replay](../../../../src/services/cron/round_finish/tests/docker_publication.rs), [tests/load/managed-koth.md](../../../../tests/load/managed-koth.md), [tests/load/arena-read.mjs](../../../../tests/load/arena-read.mjs), real runtime lifecycle |
| Arena impact frame time and context loss | [impact physics tests](../../../../web/src/utils/ArenaImpactPhysics.test.ts) | [fixed-rate frame benchmark](../../../../tests/visual/arena-impact-performance.mjs), [browser audit](../../../../tests/visual/attack-arena.mjs) |
| Live-only globe land and actionable notices | [ArenaCountries.test.ts](../../../../web/src/utils/ArenaCountries.test.ts), [ArenaGlobeDom.test.ts](../../../../web/src/utils/ArenaGlobeDom.test.ts), [CompetitionStatus.test.ts](../../../../web/src/components/competition/CompetitionStatus.test.ts) | [attack-arena.mjs](../../../../tests/visual/attack-arena.mjs), [event-navigation.mjs](../../../../tests/visual/event-navigation.mjs): desktop/320px land, keyboard disclosures, next action, and removal of duplicate team-menu feed |
| Runtime image availability | [Repair tests](../../../../src/services/challenge_builds/repair/tests.rs), [real Docker lifecycle](../../../../src/controllers/game/containers/image_repair_start_tests/retry.rs) | `challenge_builds::repair` and `first_start_publishes_repaired_image_without_a_retry` with disposable PostgreSQL and Docker |
| Rolling web assets | [Replica tests](../../../../src/server/frontend_assets/tests.rs) | `server::frontend_assets` covers both generations, live pins and cleanup |
| Docker retry/first start | [src/services/container/real_docker_tests.rs](../../../../src/services/container/real_docker_tests.rs), [src/services/image_preflight/](../../../../src/services/image_preflight/) | Same-run Docker retry/adoption and repaired-image CI regressions |
| Runtime profile switching and MicroVM isolation | [router/registration tests](../../../../src/services/container/profiles/tests.rs), [editor/recovery PostgreSQL tests](../../../../src/controllers/edit/challenges/runtime_profile_tests.rs), [YAML sync regressions](../../../../src/services/git_sync/tests/runtime_profile_regression.rs), [real lifecycle/capacity tests](../../../../src/services/container/profiles/real_tests.rs), [Kata wire tests](../../../../src/services/k8s/retry_tests.rs) | [test-runtime-profiles.sh](../../../../scripts/test-runtime-profiles.sh) requires real KVM/Kata and verifies all six directions; [runtime-profiles.mjs](../../../../tests/visual/runtime-profiles.mjs) checks editor confirmation and live badge geometry in both themes down to 320px |
| Trusted worker | Agent/protocol tests and Docker integration tests | [tests/load/worker-plane-local.mjs](../../../../tests/load/worker-plane-local.mjs), [tests/load/worker-plane.mjs](../../../../tests/load/worker-plane.mjs); Linux and Windows gates |
| BYOC / VPN / proxy | Tunnel/lease/auth tests; [tests/load/byoc.mjs](../../../../tests/load/byoc.mjs), [scripts/check-event-vpn.mjs](../../../../scripts/check-event-vpn.mjs) | Real agent connection/revocation/restart on the intended topology |
| Live session revocation | Ignored PostgreSQL filters `durable_session_` and `services::authorization_lease::changes::tests::postgres`. See the [two-pool fixture](../../../../src/services/authorization_lease/test_support.rs) and [idle and missed-change cases](../../../../src/services/authorization_lease/changes/tests.rs) | Verify [session behavior](../../../../docs/deploy/scaling.md#live-session-authorization) with actual transports, pool pressure, reconnects and lost hints |
| Game writer pool usage | Run the ignored [review transaction tests](../../../../src/controllers/edit/challenges/review_transaction_tests.rs) with disposable PostgreSQL. Include cancellation, commit errors, reauthorization and concurrent reads | Measure [runtime overlap](../../../../docs/deploy/scaling.md#challenge-review-and-repository-removal) separately |
| Capture/security/evidence | Owner's real DB/runtime tests | [tests/load/cheat-acceptance.mjs](../../../../tests/load/cheat-acceptance.mjs), [tests/load/monitor-history.mjs](../../../../tests/load/monitor-history.mjs), [tests/load/monitor-evidence-inventory.mjs](../../../../tests/load/monitor-evidence-inventory.mjs) |
| Upload/download/storage | Storage, upload, blob-reference and authorization tests | [tests/load/asset-download.mjs](../../../../tests/load/asset-download.mjs), [tests/load/image-storage.mjs](../../../../tests/load/image-storage.mjs), retention/readback checks |
| Caches / Redis recovery | Cache tests, response-key/invalidation tests | [tests/load/redis-outage.mjs](../../../../tests/load/redis-outage.mjs), fixed-rate affected reads with correct authorization/visibility |
| Deployment / network policy | [scripts/validate-compose-security.sh](../../../../scripts/validate-compose-security.sh), [scripts/validate-helm-chart.sh](../../../../scripts/validate-helm-chart.sh) | Docker firewall tests, real Kubernetes callback isolation, live role/digest checks |
| Load harness / CI scripts | [tests/load/test/](../../../../tests/load/test/), [tests/load/package.json](../../../../tests/load/package.json) | Harness contracts and exact failing workflow phase |
| Coordinated release version | [Release command](../../../../scripts/release.py), [version check](../../../../scripts/check-release-versions.py), [regressions](../../../../scripts/test-release-versions.py) | Run the version check and regressions with Python 3.11+. Preview the coordinated package and chart bump with `python3 scripts/release.py --dry-run`. |
| Installation and first administrator | [installer](../../../../scripts/install.sh), [bootstrap fixtures](../../../../scripts/test-install.sh), [terminal UX regressions](../../../../scripts/test-install-ux.py), [Docker setup regressions](../../../../src/services/bootstrap_admin_tests.rs) | Piped local/public/advanced prompts, automatic verifier and checksum rejection, early failures, configuration without runtime devices; real PostgreSQL tests cover persistent tokens, concurrent startup, and consumption on registration |
| Navigation skill docs | `node --test .agents/skills/rsctf-engineering/scripts/check-navigation.test.mjs`, then `node .agents/skills/rsctf-engineering/scripts/check-navigation.mjs` | Link/module/page coverage plus source review; [effectiveness evidence](navigation-effectiveness.md) |

A test's name or source presence is discovery, not evidence it ran. Record exact
filters, environment-dependent ignores, runtime/backend and tested source SHA.
Browser interception proves UI behavior against fixtures; database/runtime tests
prove server boundaries separately.

## Rust commands and infrastructure

The native error inbox uses `error_inbox` service tests and `error_reports`
controller tests, including ignored PostgreSQL tests. Control-job correlation
is covered by `error_inbox_job_reference_survives_claim_and_idempotent_retry`;
the native revision queue test covers build correlation across lease recovery.
[The browser journey](../../../../tests/visual/error-inbox.mjs) checks populated,
empty, detail and feedback views at desktop/320px, status changes and reporting
transport failures with intercepted APIs. It also checks the real build for
public map leakage, bundle identity, and keyboard access to mapped frames.
Run it after building the client. [UI index fixtures](../../../../web/src/utils/UiTrace.test.ts)
cover vendor boundaries and banner offsets. [Resolver regressions](../../../../src/services/error_inbox/ui_traces/tests.rs)
cover exact matches, stale builds and PostgreSQL occurrence storage.

Use the bounded wrapper for every local Cargo invocation, including agent crates.
These are examples, not a command to run every suite after a small docs edit:

```sh
scripts/bounded-cargo.sh test --locked --lib oauth -- --nocapture
scripts/bounded-cargo.sh test --locked --lib oauth -- --ignored --nocapture
scripts/bounded-cargo.sh test --manifest-path lib/worker-protocol/Cargo.toml --locked
scripts/bounded-cargo.sh test --manifest-path agents/worker-agent/Cargo.toml --locked
scripts/bounded-cargo.sh test --manifest-path agents/byoc-agent/Cargo.toml --locked
```

Read each test's configuration helper first; an `--ignored` filter alone does not
provision services. Use disposable PostgreSQL/Redis/Docker fixtures. The exact
coverage database selection/exclusions live in
[scripts/coverage/services.json](../../../../scripts/coverage/services.json), [scripts/coverage/run.mjs](../../../../scripts/coverage/run.mjs),
[scripts/coverage/partition.mjs](../../../../scripts/coverage/partition.mjs), and [.github/workflows/ci.yml](../../../../.github/workflows/ci.yml).
Do not point fixture cleanup at a live database or print credential environments.

Final applicable Rust checks, after the implementation batch settles:

```sh
scripts/bounded-cargo.sh fmt --all -- --check
scripts/bounded-cargo.sh build --all-targets --all-features --locked
scripts/bounded-cargo.sh test --all-targets --all-features --locked
scripts/bounded-cargo.sh clippy --all-targets --all-features --locked -- -D warnings
```

## Frontend and browser commands

[web/scripts/run-tests.mjs](../../../../web/scripts/run-tests.mjs) owns client test discovery;
[web/package.json](../../../../web/package.json) also includes visual-harness contract tests.
The wrapper changes into `web/` and invokes pnpm. Do not run the Rust/frontend
wrappers concurrently; they share one cross-worktree build slot.

```sh
scripts/bounded-frontend.sh install --frozen-lockfile
scripts/bounded-frontend.sh check
scripts/bounded-frontend.sh lint:check
scripts/bounded-frontend.sh test
scripts/bounded-frontend.sh build
scripts/bounded-frontend.sh exec node ../tests/visual/account-access.mjs
scripts/bounded-frontend.sh exec node ../tests/visual/team-access.mjs
scripts/bounded-frontend.sh exec node ../tests/visual/design-ux.mjs
```

Focused browser suites cover accounts, teams, competition workspaces, A&D,
arena rendering, URL/hash navigation, writeups/PDF, guide and community pages.
Read [tests/visual/README.md](../../../../tests/visual/README.md) and each harness's target/fixture defaults
before running it; some require a built client or preview server. For every-page
discovery/selection, reuse [tests/visual/route-catalog.mjs](../../../../tests/visual/route-catalog.mjs) and
[tests/visual/audit.mjs](../../../../tests/visual/audit.mjs). Provide dynamic fixture IDs and secret-file
credentials only when the selected harness requires them. Inspect screenshots
as well as automated Axe/overflow/runtime results.

## Load, performance and evidence

Use [tests/load/README.md](../../../../tests/load/README.md) to choose the scenario and its disposable fixture:
player/lifecycle, polled reads, scoreboard, admin/edit operations, captures,
anti-cheat, donations, repositories, storage, BYOC and trusted workers.
[tests/load/k6/](../../../../tests/load/k6/) owns k6 scenarios; Node orchestrators share
[tests/load/lib.mjs](../../../../tests/load/lib.mjs) and [tests/load/process-control.mjs](../../../../tests/load/process-control.mjs).

```sh
npm --prefix tests/load test
rg -n '^## ' tests/load/REPORT.md
rg --files tests/load | rg 'scoreboard|cache|storage|retention|worker|byoc'
```

[tests/load/REPORT.md](../../../../tests/load/REPORT.md), [tests/load/results/](../../../../tests/load/results/) and retained scenario JSON
are historical evidence, not current capacity guarantees. Compare the same source
scenario, fixed arrival rate, dataset, topology and host; retain latency
distributions, CPU/RAM, errors/drops and integrity checks. Component gains do not
establish whole-platform gains. Architecture-only benchmark programs/results
must be read on their branch until merged; do not invent commands on main.

## CI and release navigation

| Gate / artifact | Source of truth |
| --- | --- |
| Which checks run and whether skips are allowed | [scripts/ci-plan.mjs](../../../../scripts/ci-plan.mjs); unknown paths/manual/publication runs select all |
| CI jobs, service fixtures, required aggregate | [.github/workflows/ci.yml](../../../../.github/workflows/ci.yml) |
| Formatting, size, installer/proxy/convention checks | `repository-conventions` in the CI workflow, including engineering navigation links and the 1000-line limit across server, agent, and worker-protocol source |
| Docs/PDF verification and publication | [.github/workflows/docs-build.yml](../../../../.github/workflows/docs-build.yml), [.github/workflows/docs.yml](../../../../.github/workflows/docs.yml), [docs/package.json](../../../../docs/package.json) |
| Server and BYOC native/multiarch image build, assembly, attestation | [.github/workflows/image.yml](../../../../.github/workflows/image.yml), [Dockerfile](../../../../Dockerfile), [agents/byoc-agent/Dockerfile](../../../../agents/byoc-agent/Dockerfile), [deploy/Dockerfile.release](../../../../deploy/Dockerfile.release) |
| Automatic release | [Main push](../../../../.github/workflows/release-main.yml) calls `prepare_main` in the [release command](../../../../scripts/release.py). [Image verification](../../../../.github/workflows/image.yml) gates `publish_prepared`, tagging and publisher dispatch. Check [release regressions](../../../../scripts/test-release-versions.py) and [workflow contracts](../../../../tests/load/test/workflow-performance.test.mjs). |
| Coordinated version and main-ancestry checks | [.github/workflows/release-validation.yml](../../../../.github/workflows/release-validation.yml) |
| Worker native artifacts and release | [.github/workflows/worker-agent-release.yml](../../../../.github/workflows/worker-agent-release.yml) |
| Helm publication | [.github/workflows/chart.yml](../../../../.github/workflows/chart.yml), [charts/rsctf/Chart.yaml](../../../../charts/rsctf/Chart.yaml) |
| Managed KotH load / linker experiment | [.github/workflows/managed-koth-load.yml](../../../../.github/workflows/managed-koth-load.yml), [.github/workflows/linker-benchmark.yml](../../../../.github/workflows/linker-benchmark.yml) |

Managed KotH participant setup uses [real login admission](../../../../tests/load/managed-koth-session.mjs)
before direct-link and rotation checks. Its [session regressions](../../../../tests/load/test/managed-koth-session.test.mjs)
cover failed logins and missing live-event identity evidence; a synthetic JWT alone
does not satisfy an active event's admission boundary.

Follow the [publication and production checklist](verification-release.md) for the verified commit, image digest, and rollout evidence.

Engineering skill `SKILL.md` and `references/*.md` changes alone use the PR's
planner, repository conventions (including navigation), harness contracts, and
aggregate gate. They do not select application builds. Skill scripts/data, CI
selector changes, unknown paths, and manual/publication runs retain full checks;
mixed changes retain each affected component's checks.
