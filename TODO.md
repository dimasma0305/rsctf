# TODO

The [improvement rollout](IMPROVEMENTS.md) tracks UI/UX and backend work by
feature. Verify historical findings against the current implementation before
starting a task.

## Evidence and rollout

The baseline at `2f48b92a` has 43 open items. Check an item only after its
acceptance criteria have evidence. A linked regression identifies coverage
in source. Execution and rollout are tracked separately.

| Item | Implementation | Verification | Rollout |
| --- | --- | --- | --- |
| P0 submission identity | [Per-item evidence](src/controllers/game/ad/attribution.rs) and [personal token authentication](src/services/ad/api_token.rs) | Passed the [migrated event API test](src/controllers/game/ad/attribution_tests.rs) for sessions, personal and shared tokens, duplicates, rotation and revocation. [Toolkit browser tests](web/e2e/runtime-readiness.spec.mjs) passed on desktop and compact screens. | [Migration 0414](docs/deploy/operations.md#update-docker-compose) requires a coordinated cutover. Production deployment is separate. |
| P0 first blood | [Canonical result](src/services/first_blood.rs) and [team and player standings](src/controllers/game/combined_scoreboard/recognition.rs) | Passed [PostgreSQL concurrency, retries, later rounds and historical team attribution](src/controllers/game/ad/submit_insert_tests.rs), [frozen solver pages](src/controllers/game/solver_page_tests.rs) and [desktop and compact standings](web/e2e/round-status.spec.mjs). | Earlier A&D captures stay team-only. No historical scores were rewritten. |
| P0 round change | [Leased round checkpoint](src/services/ad/reset/recovery.rs), [publication retry](src/services/ad/reset.rs) and [atomic lease and receipt checks](src/services/ad/engine/service_reset.rs) | Passed locally for [PostgreSQL expiry and takeover](src/services/ad/engine/service_reset_pg_tests.rs), [round 49 and reclaimed candidate](src/services/ad/reset_runtime_tests.rs). Pending [hosted rollback](src/controllers/game/ad/player_native_patch_tests.rs) | Local only. Drain older executors before relying on the lease checks |
| P0 SLA | [Delivery and organizer attribution across rounds](src/services/ad/reset/recovery.rs) and [verdict precedence](src/services/ad/scoring/evidence.rs) | Passed locally for [interruption, player downtime and restart spanning two ticks](src/services/ad/engine/service_reset_pg_tests.rs) and [cutoff](src/services/ad/scoring/evidence_cutoff_tests.rs) regressions | Local only. No historical corrections |
| P0 timers | [Independent deadlines](src/migrations/m0407_ad_service_cooldowns.rs), [server](src/services/ad/engine/service_reset.rs) and [one job per card](web/src/components/competition/ServiceReplacement.tsx) | Passed the [0405 upgrade after a reset or recent deployment](src/controllers/game/ad/player_upgrade_tests.rs). Pending [activation](src/controllers/game/ad/player_activation_tests.rs), [reset](src/controllers/game/ad/player_reset_tests.rs) and [lost receipt, revision switches and rollback during slow history refresh](web/e2e/ad-patch-starter.spec.mjs) | [Exclusive cutover](docs/deploy/operations.md#update-docker-compose) required for 0407. Keep existing reset times and the remaining 30-second window for recorded ZIP deployments |
| P0 flag file | [Verified initialization](src/services/ad/engine/provision_flag.rs) and [destination environment checks](lib/worker-protocol/src/flag_environment.rs) at launch and replay | Pending [first tick and rotation](src/services/ad/reset_fixture.rs), [Docker profiles](src/services/container/profiles/real_tests.rs), [Kubernetes admission](src/services/k8s/retry_tests.rs), [legacy worker replacement](agents/worker-agent/src/runtime/docker/integration_tests.rs) and checker runs | [Coordinated upgrade](docs/deploy/operations.md#upgrade-hosted-flag-delivery) and controlled service replacement still required |
| P0 Settlement Committee | Local finals Dockerfile based on `dcc695a` updated to the [Chainpit v2.0.4](https://github.com/TCP1P/chainpit/releases/tag/v2.0.4) EVM index | Release verification record and registry agree on `sha256:21bf39412c0ee640b9663f0a269458d6beeac7d89d0585307dc0275ac2440b7a`. Fresh build, sync and plain HTTP proof of work pending | Private derived image must be published and its own digest pinned in `challenge.yaml` before rollout |

| Item | Implementation | Verification | Rollout |
| --- | --- | --- | --- |
| P1 SSH form | [Challenge form](web/src/components/competition/AdSshProof.tsx) supports ordinary scoring with or without the [proof gate](src/services/ad/ssh/own_flag.rs). Ling sat set and Salad Signer omit that gate in finals commit `dcc695a8` | Passed [keyboard focus, repeated Enter and scoring feedback](web/e2e/ad-ssh-scoring.spec.mjs), [proof UI](web/e2e/ad-patch-starter.spec.mjs), [API](src/services/ad/ssh/own_flag_tests.rs). Pending feedback on both imported challenges | Local only. Own-team proof is opt-in. No finals SSH policy changes |
| P1 team status and timer | [Challenge state](src/controllers/game/ad/state_tail.rs) and [card](web/src/components/AdChallengePanel.tsx) | Passed [browser polling, expiry and teammate renewal](web/e2e/ad-patch-starter.spec.mjs) | Local only |
| P1 advertised gateway | Existing [endpoint selection](src/services/ad/ssh/endpoint.rs), [port-aware policy](src/services/ad/vpn/reconcile.rs) and [peer generation and route checks](src/services/ad/vpn/firewall.rs) | Pending [port change](src/services/ad/vpn/reconcile_tests.rs), [rule drift and kernel fixture](src/services/ad/vpn/firewall_tests.rs), restart and reconciliation | LAN route verification pending |
| P1 bonus removal | [Super Admin control](web/src/components/admin/RemoveBloodBonus.tsx), [post-lock deadline and atomic audit](src/controllers/edit/games/bonus.rs) and [operator guide](docs/organizers/games.md#remove-blood-bonuses-during-play) | Pending [preview validation](web/src/utils/BloodPreview.test.ts), [standings and badges](src/controllers/game/combined_scoreboard/bonus/tests.rs), PostgreSQL expiry and audit rollback, [keyboard, Axe and lost reply](web/e2e/event-workspace.spec.mjs) | Local only. Refresh in-flight previews after upgrading all replicas. Leave Game 3 unchanged |
| P1 event processes | [Round replay](src/services/ad/engine/rounds/successor.rs), [pipeline lease](src/services/ad/engine/round_completion.rs) and [handover procedure](docs/deploy/operations.md#hand-over-a-temporary-event-web-process) | Passed [PostgreSQL scheduler handover](src/services/cron/round_finish/worker_delivery/tests.rs). Pending operator inventory and uninterrupted submissions through the actual event proxy | No proxy or process change |
| P1 LAN writeup | [Retry identity](web/src/utils/BlobUploadOperations.ts) and [dialog](web/src/components/WriteupSubmitModal.tsx) distinguish a retained PDF from another selection with matching metadata. [Locked receipts](src/services/blob_refs/writeups.rs) distinguish a replay from a fresh submission for scanning and audit. [Status](src/controllers/game/writeup.rs) reads the committed team file even when membership is cached | Passed [PostgreSQL concurrent retries, audit counts, two teams sharing a PDF and stale replies](src/controllers/game/writeup_tests.rs) and [browser contexts](web/e2e/writeup-upload.spec.mjs). Pending a released build with a fresh login in an isolated event | Local only. Browser fixtures use simulated responses |
| P1 private HTTP IDs | Replaced 15 direct application call sites with [createUuid](web/src/utils/Uuid.ts) | Passed [secure fallback](web/src/utils/Uuid.test.ts) and [retry identity](web/src/utils/EventVpnOverrideOperations.test.ts) | Local only |
| P1 expiry contract | [Server](src/controllers/game/ad/scoreboard.rs) and [client](web/src/Api.ts) retain nullable `sshProofExpiresAtRound` | Passed [explicit null, expiry and renewal](src/services/ad/ssh/own_flag_tests.rs), [older response without expiry](web/e2e/ad-patch-starter.spec.mjs), strict typecheck. Pending comparison with deployed source | Deployed source unverified |
| P1 version alignment | Server and agent manifests and lockfiles plus [Helm](charts/rsctf/Chart.yaml) declare 0.1.229 at baseline. [Compose inspection](scripts/rsctf_services.py) compares intended replica counts, immutable image, version and commit | Passed the [release version check](scripts/check-release-versions.py), [manifest regressions](scripts/test-release-versions.py), [two-replica Docker regression](scripts/test-manage.py). Pending [LAN inventory](docs/deploy/operations.md#check-a-compose-release) | Versioning is automatic on main. No LAN deployment |
| P2 SSH prerequisites | [Card](web/src/components/competition/AdSshProof.tsx) distinguishes missing, active and expired proofs, missing key and unavailable address | Passed [browser and API regressions](web/e2e/ad-patch-starter.spec.mjs) | Local only |
| P2 team services | [Own service panel](web/src/components/AdChallengePanel.tsx) shows [server read time](src/controllers/game/ad/scoreboard.rs), announces address changes and hides stale copy controls. Cross-team directory unimplemented | Passed [refresh failures](web/src/components/AdChallengePanel.test.ts) and [keyboard copy after a port change](web/e2e/ad-patch-starter.spec.mjs). Visibility and privacy checks outstanding | Local only. Optional timestamp for mixed versions. No change to participant access |
| P2 verdict history | [Scoped API](src/controllers/edit/ad/timeline.rs) and [Ops dialog](web/src/components/admin/AdServiceHistoryDialog.tsx) | Passed [PostgreSQL](src/controllers/edit/ad/state_tests.rs) and [browser revocation](web/e2e/event-workspace.spec.mjs) | Local only. New partial job index |
| P2 SLA review | [Scoped preview and audit](src/services/ad/review/mod.rs), [scoring](src/services/ad/scoring/evidence.rs) and [reversible UI](web/src/components/admin/AdSlaDecision.tsx) | Passed [PostgreSQL live and settled comparison](src/controllers/edit/ad/state_tests.rs), [archive restore](src/controllers/edit/data_transfer/db_tests.rs), [client validation](web/src/utils/AdSlaReview.test.ts) and [keyboard and lost reply](web/e2e/event-workspace.spec.mjs) | Local only. Apply [migration 0409](src/migrations/m0409_ad_sla_decisions.rs) and upgrade all scoring readers before using review |
| P2 roster CSV | Existing [signature fallback](web/src/utils/Sha256.ts) | Passed [known bytes](web/src/utils/Sha256.test.ts) and [HTTP/HTTPS request digests](web/e2e/user-import-review.spec.mjs) | No live import |
| P2 writeup landmark | [Shared modal](web/src/components/AccessibleModal.tsx) | Passed [desktop and 320 px Axe journey](web/e2e/writeup-upload.spec.mjs) | Local only |
| P2 upload errors | [Dialog](web/src/components/WriteupSubmitModal.tsx) retains the PDF and distinguishes preparation from a missing reply | Passed [preparation, status check and retry](web/src/components/WriteupSubmitModal.test.ts) and [private HTTP preparation failure followed by a lost reply](web/e2e/writeup-upload.spec.mjs) | Local only |
| P3 ZIP visibility | [Publication policy](src/migrations/m0405_ad_zip_sharing.rs) and [finalized tick filter](src/services/ad/patches/activity.rs) match the three manifests at `dcc695a`. [ZIP dialog](web/src/components/competition/AdPatchActivity.tsx) releases cached downloads when access or sharing is withdrawn | Passed [two-team synthetic ZIPs](src/controllers/game/ad/patch_preview/tests/activity/finals.rs). Pending [open-dialog revocation, private counts and focus](web/e2e/ad-patch-starter.spec.mjs) and confirmation of the imported event's ten-tick setting | Local UI changes only. Server policy retained. No live downloads |
| P3 concurrent replacements | [Two-team, three-challenge regression](src/controllers/game/ad/player_finals_tests.rs) uses [native ZIP builds](src/controllers/game/ad/player_native_patch_tests.rs), both gameplay slots and the resumed scheduler | Pending [CI](.github/workflows/ci.yml) with smoke images and a separate isolated run with actual finals manifests. Check address and flag continuity, verdicts, candidate retention and live versus settled standings | Local test only. No finals services changed |
| P3 VPN and enrollment | [Worker inventory](web/src/pages/admin/workers.tsx), [loopback fixture](tests/load/worker-plane-local.mjs) and [separate path rehearsal](docs/deploy/workers.md#verify-enrollment-on-lan-and-netbird) | LAN and NetBird handshakes, worker enrollment, cleanup and access-rule inventory outstanding | No peers or workers provisioned |
| P3 release checks | See verification rows below | Load harness contracts passed locally. Use the integrated release run for the candidate | Production rollout separate |

| Item | Implementation | Verification | Rollout |
| --- | --- | --- | --- |
| Reliability, session revocation | [Transactional generations](src/migrations/m0412_session_authorization.sql), [shared reader](src/services/authorization_lease/changes.rs) and [bounded rechecks](src/services/authorization_lease.rs) for proxy, SSH, worker assignment and BYOC | Passed [two-pool disconnect and reconnection](src/services/authorization_lease/test_support.rs), [2,048 subscriptions and missed updates](src/services/authorization_lease/changes/tests.rs). Pending real transport and query measurements | Local only. Apply [0412](src/migrations/m0412_session_authorization.rs) and observe [pool and session health](docs/deploy/scaling.md#live-session-authorization) on all replicas |
| Reliability, shared reopens | [Fixed observation window](src/services/player_containers/operations_shared.rs) and [lease and authorization checks](src/services/player_containers/shared.rs) | Passed [PostgreSQL contention](src/services/player_containers/operations_tests.rs) and [real Docker](src/controllers/game/containers/image_repair_start_tests/reopen.rs). Pending [fixed-rate comparison](tests/load/shared-open.mjs) | Local only. [Migration 0410](src/migrations/m0410_shared_open_receipts.rs) leaves existing receipts unverified |
| Reliability, anonymous asset cache | [4,096 slots per namespace and authoritative generation reads](src/services/asset_invalidation.rs), [exact identity matching](src/controllers/assets/authorization.rs) and [query and storage counters](docs/deploy/monitoring.md) | Passed [cardinality](src/controllers/assets/authorization/tests.rs), [in-flight invalidation and Redis interruption](src/controllers/assets_cache_tests.rs). Pending [fixed-rate comparison](tests/load/README.md) | Original cache keys expire by TTL after old replicas stop. Measure shared generation reads across replicas |
| Reliability, roster and game locks | [Profile writes](src/services/team_mutations.rs), [member removal](src/services/team_mutations/removal.rs) and [peer revocation](src/services/ad/vpn/mod.rs). [Organizer control](src/services/game_authorization.rs) and [challenge review](src/controllers/edit/challenges/review.rs) reuse the transition session. [Repository removal](src/services/git_sync/repository.rs) shares the game transaction | Pending [single-writer pool, cancellation and failed commit](src/services/team_mutations/tests.rs), [lease takeover](src/services/team_mutations/removal/tests.rs), [review and removal](src/controllers/edit/challenges/review_transaction_tests.rs) and [teardown retry](src/controllers/team/revocation_tests.rs) | Local only. Apply [0411](src/migrations/m0411_team_removal_leases.rs) and [coordinate the rollout](docs/deploy/scaling.md#team-profile-and-membership-changes). [Pool sizing under external work](docs/deploy/scaling.md#challenge-review-and-repository-removal) still needs measurement |
| Reliability, game control | [Organizer preview publication](src/services/player_containers/publication.rs), [cleanup](src/services/player_containers/reaping.rs) and [final game lock](src/services/challenge_lifecycle/preview.rs) | Pending [stale ownership, competing publication and teardown](src/services/challenge_lifecycle/preview/tests.rs), runtime failure and pool pressure checks | Local only. [Coordinate all preview writers](docs/deploy/scaling.md#challenge-preview-teardown) |
| Architecture, coordinated restore | [Version replay and missing history](tests/load/restore-drill/history.mjs), [working-storage peer](tests/load/restore-drill/working.py) and [timed restore](tests/load/restore-drill.mjs) | Pending [fixture boundaries](tests/load/test/restore-drill.test.mjs), plain and versioned RustFS, [two-host drill](tests/load/README.md#two-host-working-storage) and observed recovery times | Disposable fixtures only. CI runs two local processes |
| ARCH-03 queue fairness | [Two-engine workload](tests/load/control-job-fairness/run.mjs), [per-game and replica distributions](tests/load/control-job-fairness/model.mjs) and [health and exporter probes](tests/load/k6/control-job-fairness.js) | Pending [harness regressions](tests/load/test/control-job-fairness.test.mjs), [PostgreSQL admission](src/services/control_jobs/supervisor_pg_tests.rs) and [paired Docker measurements](tests/load/README.md#control-job-fairness) from durable enqueue through publication | Local fixture only. No concurrency limit change |
| ARCH-04 executor restart | [Atomic generation and route publication](src/services/workload_rollouts.rs), [session readiness](src/services/worker_store/workloads/ready_session.sql), [durable rollout client](tests/load/worker-rollout.mjs) and [native restart drill](tests/load/control-job-shutdown/native.mjs) | Passed [PostgreSQL](src/services/workload_rollouts/tests/postgres.rs), [harness contracts](tests/load/test/worker-restart.test.mjs). Pending [native Docker run](tests/load/README.md#native-worker-restart) through the 900-second lease, duplicate checks and teardown | Local only. Keep accelerated synthetic CI evidence separate |
| ARCH-07 runtime isolation | [Control routing](src/server.rs), [singleton gate](src/services/health.rs), [receipt retirement](src/services/player_containers/operations.rs) and [socket-free overlay](deploy/compose.roles.runtime.yml) | Pending [PostgreSQL and Docker replay across owner reconstruction](src/controllers/game/containers/image_repair_start_tests/routed.rs), [presence](src/services/runtime_topology.rs), [ingress](tests/load/test/caddy-scaling.test.mjs), [permissions](scripts/validate-compose-security.sh), two web replicas, process interruption, A&D reset and paired latency measurements | [Opt-in single-host Docker](docs/deploy/scaling.md#socket-free-web). No topology change deployed |
| ARCH-09 immutable artifacts | [Checker sources](src/services/git_sync/reviewed.rs), [atomic reference publication](src/services/git_sync/archive.rs), [bounded reads](src/storage/source_archives.rs), [closed capture publication](src/services/traffic/inventory/objects.rs), [recovery](src/services/traffic/inventory/restore.rs) and [retention](src/services/traffic/capture/retention.rs) | Pending [checker cancellation and peer preparation](src/services/git_sync/tests/checker_publication.rs), [eviction](src/storage/source_archives/tests.rs), [capture publication races](src/services/traffic/inventory/objects/tests.rs), [restore drill](tests/load/restore-drill.mjs), [read comparison](tests/load/README.md#source-archive-reads), [peer execution and recovery](tests/load/README.md#cross-host-checker-recovery) on separate hosts and provider costs | Local only. Apply [0413](src/migrations/m0413_capture_objects.sql) before [opt-in publication](docs/deploy/scaling.md#closed-capture-storage). Retain the shared working volume |
| ARCH-11 network recovery | [Capture ownership](src/services/ad/vpn/capture_policy.rs), [serialized kernel updates](src/services/ad/vpn/kernel_update.rs), [guard release](src/services/ad/vpn/firewall_atomic.rs) and [owner-checked acknowledgments](src/services/ad/vpn/coordination.rs) | Pending [lost session](src/services/ad/vpn/lease_tests.rs), [partition and handoff](tests/load/architecture-runtime.mjs), [namespace expiry](scripts/test-event-vpn-ssh.py), suspended kernel writes and [external client observations](docs/deploy/scaling.md#external-client-recovery) for VPN, SSH, BYOC, proxy and worker | Local only. Keep the singleton and verify namespace teardown separately |
| ARCH-13 monitoring | [Retry publication](src/services/control_jobs/supervisor.rs), [network recovery](src/services/ad/vpn/coordination.rs), [bounded exporter](src/services/observability/prometheus.rs) and [alerts](docs/deploy/monitoring.md#recovery-alerts) | Pending [PostgreSQL](src/services/control_jobs/supervisor_pg_tests.rs), [authentication](src/controllers/metrics/http_tests.rs), [contract](tests/load/test/metrics-contract.test.mjs), [three-role comparison](tests/load/architecture-runtime.mjs) and [fixed-rate k6](tests/load/k6/metrics-scrape.js) | Local only. Plan for 260 series per replica and validate thresholds on the target topology |
| Docker port publication | [Opt-in isolated links](src/services/container/docker/proxy_links.rs), [namespace guard](src/services/container/docker/proxy_links/guard.rs), [retry placement](src/services/container/docker/retry.rs), [identity checks](src/services/container/docker/proxy_links/inspect.rs) and [proxy routing](src/controllers/proxy/target.rs) | Pending [real Docker retry, stale endpoint and cleanup](src/services/container/docker/proxy_links/tests.rs), [observer integrity](tests/load/test/image-proxy-observer.test.mjs), callback and cross-workload isolation, authenticated stream checks and [fixed-rate measurements](tests/load/README.md#docker-proxy-comparison) | [Two-slot Compose pilot](deploy/compose.proxy-links.yml) only. No default or live change |
| Worker inventory | Existing [enrollment indicator](web/src/pages/admin/workers.tsx) retained. [Local worker fixture](tests/load/worker-plane-local.mjs) reads the same worker before enrollment, after issuance with the agent stopped and at first report | Passed [phase assertions](tests/load/test/worker-plane.test.mjs), [browser through disconnect](web/e2e/admin-directory.spec.mjs). Pending real enrollment through first report | Deployed inventory verification pending |

| Verification item | Implementation | Evidence needed | Rollout |
| --- | --- | --- | --- |
| Failure boundaries | Regressions linked per item above | PostgreSQL, runtime, worker and browser results on the candidate | Local PostgreSQL and Redis checks passed. Docker covered reset recovery and lost-reply replay across control restarts |
| Local gates | [Check map](.agents/skills/rsctf-engineering/references/checks-map.md) | Bounded Rust and frontend gates, browser and Axe artifacts | Local frontend and visual contract tests passed. The six changed desktop and compact suites covered 110 cases after focused retests. Two development-only enrollment cases require a separate private HTTP origin |
| Performance | [Load workflow](.agents/skills/rsctf-engineering/references/performance-load.md) | Comparable baseline and candidate measurements with integrity checks | No capacity claims |
| Architecture references | [Role matrix](docs/deploy/scaling.md#supported-roles), [current diagram](docs/public/diagrams/rsctf-architecture.svg), [Mermaid](docs/public/diagrams/rsctf-architecture.mmd) and [operation guide](docs/deploy/operations.md) | Verify both diagrams, documentation build, final runtime roles, storage and deployment evidence | Source topology only. Historical version retained separately |
| Release verification | [Release workflow](.github/workflows/release-main.yml) | Integrated revision, immutable digest and [replica and installer verification](.agents/skills/rsctf-engineering/references/verification-release.md) | GitHub release requested. Production deployment out of scope |

## Architecture and recovery

- [ ] Extend the coordinated database, file, and object-storage restore drill to
  cover object-version history and multi-host working storage. Verify missing
  objects are detected and measure recovery time.
- [ ] **ARCH-03** Benchmark the gameplay, build, and maintenance queues at a
  fixed arrival rate. Hold builds open while submitting resets and measure queue
  age, reset latency, runtime pressure, and fairness across games and replicas
  under sustained backlog. [Executor](src/services/control_jobs.rs)
- [ ] **ARCH-04** Exercise native-worker rollout and reconnection during executor
  shutdown and restart. Measure recovery through the production lease wait and
  check for duplicate runtimes and stale writes. [Executor](src/services/control_jobs.rs)
- [ ] **ARCH-07** Delegate privileged container operations to isolated runtime
  owners so web replicas can run without a Docker socket. Verify create, reset,
  and destroy across lost replies and executor restarts. Check authorization,
  ownership, capacity, stale-command handling, and added request latency.
  [Player container lifecycle](src/controllers/game/containers.rs)
- [ ] **ARCH-09** Publish suitable immutable checker and repository artifacts
  to object storage. Integrate completed captures with durable references,
  bounded local caches, downloads, inventory reconciliation, and retention.
  Preserve shared POSIX semantics for mutable working files. Test
  multi-host artifact publication, execution, eviction, interrupted uploads,
  concurrent deletion, and restore. Compare storage, request and transfer
  costs, and cold and warm latency. [Shared storage requirements](docs/deploy/scaling.md)
- [ ] **ARCH-11** Verify kernel route fencing and external VPN, SSH, BYOC,
  proxy, and trusted-worker reconnection during owner loss, partition, and
  rolling replacement. Measure recovery against explicit targets and check
  for stale routes and overlapping owners. [Network lease](src/services/ad/vpn/lease.rs)
- [ ] **ARCH-13** Complete retry and network-recovery metrics and verify access,
  label cardinality, and multi-replica aggregation under sustained load with
  those metrics enabled. Document operator alert thresholds.
  [Metrics](src/services/observability.rs)

## Docker runtime scalability

- [ ] Remove per-container host-port publication where the authenticated platform
  proxy can reach a workload on an isolated internal network. Preserve workload
  isolation, VPN-only A&D access, and callback authentication. Compare daemon
  CPU, process count, connection tracking, startup latency, and cleanup integrity
  at a fixed workload before changing the default. [Deployment guide](docs/deploy/scaling.md)

## TryHards finals follow-up

### P0 — Competition fairness and recovery

- [x] Record who submits each A&D flag through the player UI or API, including
  each item in a batch. Store the authenticated player ID, team at submission,
  challenge, server timestamp and verdict. Support player-specific API tokens
  for automated submissions. Mark shared team submissions and historical
  records without a verified player as team-only. Never infer identity from
  an IP address or log raw flags or tokens.
- [x] Award first blood once per event and challenge across all teams, opponents
  and rounds. Use the first eligible accepted A&D capture or the first eligible
  full Jeopardy solve. Credit that same result once to the team and once to
  the verified submitter. If the winner is team-only, leave the individual
  credit unassigned. Use this rule for live announcements and combined team
  and individual standings. Test simultaneous submissions, retries, multiple
  opponents, later rounds, partial solves and missing player identities.

- [ ] Fix the A&D deployment race when a round changes after reset preparation.
  Reproduce the Field Notes round 49 failure by advancing the round after the
  old endpoint is withdrawn. Restore service automatically at the same address
  with the current round's flag and preserve the last working revision.
  [Service replacement](src/services/ad/reset.rs)
- [ ] Exclude only checks interrupted by a confirmed platform failure from SLA.
  Preserve completed verdicts, player-caused downtime and normal recovery
  credit. Use a fixture for leftshots' Field Notes round 49 incident. The
  historical correction has already been applied.
- [ ] Separate A&D cooldowns for each team's service. Allow 30 seconds between
  ZIP deployments and keep the default reset cooldown at 5 minutes. Allow
  immediate rollback to an available previous image once the active operation
  finishes, even during either cooldown. Keep one replacement active at a time.
  Show the correct timer for each action and test immediate rollback after a
  bad deployment, both cooldown boundaries and concurrent requests.
- [ ] Remove `RSCTF_FLAG` from hosted A&D service environments. Its startup
  value can go stale and mislead players into submitting a warmup flag.
  Preserve rotating delivery through `RSCTF_FLAG_FILE` and the separate checker
  environment. Test the first official tick, subsequent rotations, and service
  replacements with no startup flag in the service environment.
- [ ] Check the Settlement Committee image pin in the finals repository and
  update it to the tested Chainpit v2.0.4 image digest if needed. Verify that
  proof of work starts over plain HTTP after a fresh sync and rebuild.

### P1 — Ship the live fixes in the standard release

- [ ] Integrate the inline flag submission form for SSH challenges. Verify
  submission feedback on Ling sat set and Salad Signer.
- [ ] Show team-wide SSH unlock status and time remaining. Verify that a
  teammate's accepted submission and expiry update the panel without a reload.
- [ ] Advertise the SSH gateway and restore VPN-only routing automatically
  after restart or network reconciliation. Keep key and flag checks in place.
- [ ] Release the Super Admin control for removing all three blood bonuses.
  Preview standings, recheck before confirmation and audit the change.
  Game 3 already has all three bonuses set to zero.
- [ ] Replace the temporary event web process and proxy routes with the
  standard release. Verify uninterrupted submissions and a single active
  scoring scheduler before retiring the temporary configuration.
- [ ] Verify the LAN writeup fix in a released build on plain HTTP and HTTPS.
  Test a PDF upload, a lost response and a retry that reuses the operation ID.
  Confirm the saved submission from a fresh session in an isolated event.
- [ ] Review remaining direct `crypto.randomUUID()` calls on private HTTP
  pages. Use the shared UUID helper where appropriate and test that retries
  preserve operation IDs without weakening randomness.
- [ ] Verify the deployed SSH countdown uses the same `sshProofExpiresAtRound`
  contract as the server. Run the strict typecheck against the deployed
  source and check locked, unlocked and expired states.
- [ ] Align the LAN deployment's server, agent manifests, lockfiles and Helm
  chart with one release. Verify the versions before the next rollout.

### P2 — Player and organizer experience

- [ ] Explain which SSH prerequisite is missing or expired and how to fix it.
  Distinguish an unavailable gateway from a missing key or expired unlock.
- [ ] Show **Team services** directly in the A&D challenge panel. List each
  team's name and published service address (IP and port) for that challenge
  under the existing visibility rules. Label **Your service** and **SSH gateway**
  separately. Add copy actions, a last-updated time and a notice when an
  address changes. Verify that eligible players can see published addresses
  once rounds start, even before their first flag submission, while SSH stays
  locked. Never show personal VPN addresses.
- [ ] Show per-round verdicts and failure reasons in A&D Ops alongside the
  timing of deployments, rollbacks and resets.
- [ ] Let authorized organizers preview and reverse an SLA exclusion for
  one team, challenge and round. Audit the reason and original evidence,
  recalculate standings and verify that unrelated verdicts stay unchanged.
- [ ] Reproduce roster CSV import on private HTTP without Web Crypto digest
  support. Preserve file integrity checks and test import on HTTP and HTTPS.
- [ ] Fix the duplicate banner landmark in the writeup dialog at 320px.
  Repeat the accessibility check at mobile and desktop widths.
- [ ] Distinguish writeup preparation errors from lost network responses.
  Keep the selected PDF and offer a status check when the server may have
  received the upload. Test both paths.

### P3 — Finals regression checks

- [ ] Exercise simultaneous deployments, rollbacks and resets across a tick
  boundary in a test event. Verify stable addresses, recovery, and live and
  settled scores across all three ZIP challenges.
- [ ] Verify Settlement Committee keeps deployed ZIPs private while unlocked
  players can download the starter. For Field Notes and Relay Vault v3,
  verify other teams cannot download a deployment at tick +9 and can at +10.
- [ ] Verify real VPN handshakes and worker enrollment through both LAN and
  NetBird addresses. Check the worker states below and remove test peers and
  workers. Confirm no temporary diagnostic routes or access rules remain.
- [ ] Run the browser, accessibility, load and release checks under
  [Verification for changes above](#verification-for-changes-above).

## Event smoothness and live reliability

- [ ] Publish durable authorization generations for account, participation,
  challenge, instance, key, and Event-VPN changes. Deliver invalidations to
  active sessions and reconcile missed changes with bounded work. Test proxy,
  SSH, and BYOC revocation and reconnect behavior across replicas under pool
  pressure. Check that idle database work stays bounded as socket count grows.
- [ ] Reduce exclusive-lock contention when teams reopen a reusable shared
  container to refresh its lease. Verify concurrent callers recover the same
  endpoint and measure database waiters and runtime operations under retries.
  [Player container lifecycle](src/controllers/game/containers.rs)
- [ ] Bound the number of Redis entries used for anonymous asset authorization.
  Verify the bound across distinct misses, expiry, invalidation, and Redis
  outages. Preserve protected-asset authorization and check database and
  storage load under fixed-rate requests. [Asset authorization](src/controllers/assets/authorization.rs)
- [ ] Audit remaining game-control and roster mutations for nested database
  checkouts. Move protected reads and writes onto the lock-owning transaction
  and perform external work after commit. Exercise competing mutations,
  cancellation, commit failure, and concurrent event reads with a small
  PostgreSQL pool. [Game-control admission](src/services/ad/engine/koth_auth.rs)

## Admin worker inventory

- [ ] **P2** Verify the deployed worker inventory after enrollment, before
  the first connection and after the first report.
- [x] Fix “Awaiting enrollment” after successful worker enrollment. Run
  `rsctf-worker-agent enroll` without starting the agent, then reload
  **Admin → Workers**. Use certificate issuance to distinguish an enrolled
  worker awaiting its first connection from one that still needs enrollment.
  Keep connectivity status separate. Add a browser regression test for both
  states and the first platform report. [Worker inventory](web/src/pages/admin/workers.tsx)

## Verification for changes above

- [ ] Cover each changed failure boundary using real PostgreSQL, runtime, or
  browser behavior where applicable.
- [ ] Run the bounded Rust build and tests with the required fixtures. Run
  strict frontend typechecking, lint, tests, production build, and applicable
  browser and Axe checks.
- [ ] For runtime, polling, realtime, submission, or resource changes, compare
  fixed-arrival-rate runs on the same host, dataset, release configuration,
  and topology. Record latency, errors, throughput, queue delays, resource
  use, storage growth, and recovery. Check scores, authorization, duplicate
  effects, and retained data.
- [ ] Update the architecture diagram, Mermaid source, role matrix, and
  deployment guidance for shipped design changes.
- [ ] Pass integrated CI for the release revision. For artifact changes,
  verify the immutable digest on each applicable production replica, health,
  version, changed behavior, recent logs, and relevant installer endpoints.
