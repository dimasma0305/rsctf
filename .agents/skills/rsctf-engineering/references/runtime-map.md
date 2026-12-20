# Runtime, agents, state and deployment map

Read [architecture-data.md](architecture-data.md) for ownership/security rules and
[verification-release.md](verification-release.md) before lifecycle/release work.

## Roles and startup

For an active event stuck on **Awaiting round** in source development, check
[`RSCTF_DEV_RUNTIME`](../../../../docs/reference/source-development.md#run-scheduled-events-with-hot-reload).
The [source runner](../../../../scripts/dev.mjs) defaults to preview. Docker
mode runs the combined role inside the development image with a private
network namespace. Run the [launcher tests](../../../../tests/load/test/development-workflow.test.mjs)
and verify automatic ticks and checker results separately in A&D Ops.

[Competition readiness](../../../../src/services/ad/runtime_readiness.rs) checks
the selected runtime for Docker egress conflicts. The
[scheduler](../../../../src/services/cron/scheduler.rs) skips blocked warmup launches.
Provisioning rechecks each challenge before replacement. Configuration issues
have a separate 15-minute inbox cooldown per game, challenge and reason.

Container launch outages: [Docker lifecycle](../../../../src/services/container/docker.rs)
classifies retryable failures; [bridge readiness](../../../../src/services/container/bridge_readiness.rs)
records the shared observed warning exposed by `/api/admin/runtime/docker-bridge`.
The [real Docker regressions](../../../../src/services/container/real_docker_tests.rs)
exercise retained CREATED-container adoption after a simulated network failure.
The [player image admission path](../../../../src/services/player_containers/image_repair.rs)
classifies an unavailable immutable build or a missing local image without a repair archive as terminal
for automatic retries. The Error Inbox links organizers to the affected challenge.
For missing archive-built images, trace [repair and cooldown](../../../../src/services/challenge_builds/repair.rs)
and the [bounded queue](../../../../src/services/challenge_builds/repair/queue.rs).
Failed repairs preserve the successful source build. Follow the [operator checks](../../../../docs/deploy/operations.md#recovering-a-missing-local-challenge-image).

Repository [checker preparation](../../../../src/services/git_sync/checker.rs) installs
pins from either supported checker layout and [validates the staged environment](../../../../src/services/git_sync/checker/preflight.rs)
before publication. A manual scan can repair an incomplete environment from the
same checker source during a permitted editing window. [Game cloning](../../../../src/services/game_config/clone_checkers.rs)
revalidates inherited environments before locking the observed source revisions.

The same binary supports these roles. The exact source of truth is
[src/models/internal/configs.rs](../../../../src/models/internal/configs.rs) for capabilities and validation,
[src/main.rs](../../../../src/main.rs) for actual worker registration, and
[src/startup_policy.rs](../../../../src/startup_policy.rs) for reconciliation ownership. A capability bit does
not prove every queue has a consumer: inspect startup and test the topology.

| Role | HTTP surface | Background/runtime ownership |
| --- | --- | --- |
| `all` | Public API, SPA and stateful routes | Combined maintenance, rounds and network; default monolith |
| `development` | API/SPA preview | Optional [private HTTP worker enrollment](../../../../docs/reference/source-development.md#enroll-a-development-worker-on-a-private-network) through the [development runner](../../../../scripts/dev.mjs) and [startup policy](../../../../src/startup_policy.rs). Container provisioning and the round engine stay disabled. |
| `web` | Public API and SPA | Scalable requests/feeds; no process-local tunnel owner |
| `control` | Narrow stateful API | Singleton combined maintenance, rounds, network |
| `engine` | Health and authenticated metrics | Scalable maintenance and rounds for games outside network scope |
| `network` | Narrow stateful API | Singleton VPN/SSH/tunnels/capture and rounds for games with BYOC or trusted-worker A&D |
| `migrate` | None; exits after migration | One-shot schema/bootstrap work |

Check the [game selector](../../../../src/services/cron/scheduler.rs) and
[placement predicate](../../../../src/services/ad/engine/network_bound_challenge.sql)
before an [event handover](../../../../docs/deploy/operations.md#hand-over-a-temporary-event-web-process).
The first trusted-worker A&D assignment can change which role owns the entire game.
An overlapping scheduler reuses the [stored successor](../../../../src/services/ad/engine/rounds/successor.rs).
The [pipeline lease](../../../../src/services/ad/engine/round_completion.rs)
and [PostgreSQL handover fixture](../../../../src/services/cron/round_finish/worker_delivery/tests.rs)
cover finish ownership separately from role readiness.

Supported shapes are `all x1`, `web xN + control x1`, and
`web xN + engine xN + network x1`. Split roles require Redis and shared POSIX
working storage, including when blobs use S3. Check
[docs/deploy/scaling.md](../../../../docs/deploy/scaling.md) for constraints, pool budgeting, proxy routes, and
the centralized [worker registration](../../../../src/runtime_workers.rs).

Public web and stateful routing are separated in [src/server.rs](../../../../src/server.rs).
For [socket-free web](../../../../docs/deploy/scaling.md#socket-free-web), inspect
[startup restrictions](../../../../src/startup_policy.rs), [owner admission](../../../../src/services/health.rs)
and [the Docker overlay](../../../../deploy/compose.roles.runtime.yml). Keep the
controller runtime routers and Caddy matchers aligned. A direct control heartbeat
cannot satisfy a web replica configured for control routing.
`/api/stateful/...` and `/hub/containerExec...` must reach the singleton owner;
read the actual compatibility routes before changing proxy rules.
[deploy/Caddyfile](../../../../deploy/Caddyfile) and [charts/rsctf/templates/](../../../../charts/rsctf/templates/) implement the deployed
routing/probes. `/livez` is process liveness; `/healthz` is readiness, including
dependencies/topology/drain. Inspect role/capability headers and
[src/services/runtime_topology.rs](../../../../src/services/runtime_topology.rs) when a healthy process is not ready.
All serving roles also expose authenticated `GET /metrics` for operational
monitoring; see the [handler](../../../../src/controllers/metrics.rs) and
[monitoring guide](../../../../docs/deploy/monitoring.md).
Keep [job outcomes](../../../../src/services/control_jobs/transition.rs),
[network acknowledgement](../../../../src/services/ad/vpn/coordination.rs),
[sampled gauges](../../../../src/services/observability_state.rs) and the
[scrape contract](../../../../tests/load/metrics-contract.js) aligned.
Check the process fixture and fixed-rate exporter load before rollout.
For honeypots, suspicion,
and security telemetry, use the separate [cheat-detection map](cheat-detection-map.md).

## Background work

| Work | Registration / implementation |
| --- | --- |
| Maintenance, ended backends and image cleanup | [src/services/cron/mod.rs](../../../../src/services/cron/mod.rs), [src/services/cron/maintenance.rs](../../../../src/services/cron/maintenance.rs), [src/services/cron/backend_reaper.rs](../../../../src/services/cron/backend_reaper.rs), [src/services/cron/image_cleanup.rs](../../../../src/services/cron/image_cleanup.rs) |
| Round scheduler and end-of-round completion | [src/services/cron/scheduler.rs](../../../../src/services/cron/scheduler.rs), [src/services/cron/round_finish.rs](../../../../src/services/cron/round_finish.rs), [src/services/ad/engine/](../../../../src/services/ad/engine/) |
| Imports, challenge revision effects, pushback | [src/controllers/edit/test_container/import_jobs.rs](../../../../src/controllers/edit/test_container/import_jobs.rs), [src/controllers/edit/challenges/](../../../../src/controllers/edit/challenges/), [src/services/repo_binding_scheduler.rs](../../../../src/services/repo_binding_scheduler.rs) |
| Durable control jobs and lease recovery | [src/services/control_jobs.rs](../../../../src/services/control_jobs.rs), [src/services/control_jobs/](../../../../src/services/control_jobs/) |
| Native ZIP patch builds and isolated BuildKit | [Coordinator](../../../../src/services/ad/patches/builds/mod.rs), [queue and publication](../../../../src/services/ad/patches/builds/queue.rs), [bounded runner and cleanup](../../../../src/services/ad/patches/builds/runner.rs), [runtime regressions](../../../../src/services/ad/patches/builds/runtime_tests.rs) |
| Feed, mail, suspicion and retention workers | [src/startup_policy.rs](../../../../src/startup_policy.rs), [src/main.rs](../../../../src/main.rs), [src/services/mail_outbox.rs](../../../../src/services/mail_outbox.rs), [src/services/suspicion/](../../../../src/services/suspicion/), [src/services/mutation_retention.rs](../../../../src/services/mutation_retention.rs) |
| Capture, VPN and BYOC reconciliation | [src/services/traffic/capture/](../../../../src/services/traffic/capture/), [src/services/ad/vpn/](../../../../src/services/ad/vpn/), [src/services/byoc_tunnel/](../../../../src/services/byoc_tunnel/) |

For a stuck job, follow enqueue → durable row/operation ID → eligible role →
claim/expiry → execution → receipt. Search callers as well as the loop. Cancellation
of an HTTP request does not prove external Docker/Git/checker work stopped.
Control execution uses [supervised lanes](../../../../src/services/control_jobs/supervisor.rs).
[Reset, deployment and rollback admission](../../../../src/services/control_jobs/admission.rs)
retries brief lock contention and team capacity delays with the original operation
ID and service target. Event and global capacity limits still reject immediately.
[PostgreSQL tests](../../../../src/services/control_jobs/supervisor_pg_tests.rs)
cover simultaneous requests, replay and sustained overload.
The [runtime tests](../../../../src/runtime_worker_tests.rs) exercise registered
consumers. Runtime shutdown and sustained cross-game fairness still need the
end-to-end evidence tracked in TODO.md.

## Runtime adapters and trust boundaries

| Boundary | Owner / relevant evidence |
| --- | --- |
| Docker / no-runtime adapter and capacity admission | [src/services/container.rs](../../../../src/services/container.rs), [src/services/container/backend.rs](../../../../src/services/container/backend.rs), [src/services/container/docker/](../../../../src/services/container/docker/), [optional CPU/count caps and memory admission](../../../../src/services/container/capacity/), [src/services/docker_admission.rs](../../../../src/services/docker_admission.rs) |
| Isolated Docker proxy links | [Slot ownership](../../../../src/services/container/docker/proxy_links.rs), [namespace guard](../../../../src/services/container/docker/proxy_links/guard.rs), [runtime and endpoint identity](../../../../src/services/container/docker/proxy_links/inspect.rs), [authenticated target](../../../../src/controllers/proxy/target.rs) and [optional overlay](../../../../deploy/compose.proxy-links.yml) |
| Kubernetes workloads/policy/callbacks | [src/services/k8s.rs](../../../../src/services/k8s.rs), [src/services/k8s/](../../../../src/services/k8s/), [scripts/test-kubernetes-koth-callback.sh](../../../../scripts/test-kubernetes-koth-callback.sh) |
| Per-challenge Docker/Kubernetes/Kata selection and immutable instance ownership | [profile configuration/router](../../../../src/services/container/profiles/), [Kata RuntimeClass validation](../../../../src/services/k8s/profiles.rs), [deployment and retirement rules](../../../../docs/deploy/runtime-profiles.md), [real switch gate](../../../../scripts/test-runtime-profiles.sh) |
| Trusted worker server and durable desired state | [src/services/worker/](../../../../src/services/worker/), [src/services/worker_store/](../../../../src/services/worker_store/), [src/services/worker_pki.rs](../../../../src/services/worker_pki.rs) |
| Hosted A&D worker placement, private VPN listeners and replacement | [Team placement](../../../../src/services/worker/container_backend/team.rs), [VPN relay](../../../../src/services/worker/team_relay.rs), [live two-team regression](../../../../src/controllers/game/ad/player_worker_tests.rs) |
| Trusted worker native agent | [agents/worker-agent/src/main.rs](../../../../agents/worker-agent/src/main.rs), [agents/worker-agent/src/client/](../../../../agents/worker-agent/src/client/), [agents/worker-agent/src/runtime/](../../../../agents/worker-agent/src/runtime/), [agents/worker-agent/README.md](../../../../agents/worker-agent/README.md) |
| Worker A&D image and mount checks | [Generation preflight](../../../../agents/worker-agent/src/runtime/docker/stateless.rs) |
| Shared worker framing/enrollment/workload protocol | [lib/worker-protocol/src/](../../../../lib/worker-protocol/src/), [lib/worker-protocol/README.md](../../../../lib/worker-protocol/README.md) |
| Participant BYOC agent and transport | [agents/byoc-agent/src/](../../../../agents/byoc-agent/src/), [src/services/byoc_tunnel/](../../../../src/services/byoc_tunnel/), [src/controllers/game/ad/byoc/](../../../../src/controllers/game/ad/byoc/) |
| Private BYOC source history | [Agent sampler](../../../../agents/byoc-agent/src/source.rs), [tunnel collector](../../../../src/services/byoc_tunnel/source.rs), [history response](../../../../src/services/byoc_tunnel/source/history.rs), [team and admin viewer](../../../../web/src/components/competition/ByocSourceHistory.tsx) |
| Organizer reset SLA exemption | [Pending check retirement](../../../../src/services/ad/engine/service_reset.rs), [SLA denominator and recovery](../../../../src/services/ad/scoring/evidence.rs), [ranked regression](../../../../src/services/ad/scoring/evidence_cutoff_tests.rs) |
| Hosted A&D service reset, previous-image rollback and recovery | [Player actions](../../../../src/controllers/game/ad/scoreboard.rs), [eligible previous image](../../../../src/migrations/m0374_ad_previous_image_rollback.rs), [Reset job](../../../../src/services/ad/reset.rs), [endpoint retirement and scoring transaction](../../../../src/services/ad/engine/service_reset.rs), [automatic repair and round flag](../../../../src/services/ad/engine/provision_flag.rs), [PostgreSQL recovery test](../../../../src/services/ad/engine/service_reset_pg_tests.rs) |
| IP retention during hosted Docker resets, patch activation and rollback | [Address selection](../../../../src/services/ad/reset.rs), [retired address checkpoint](../../../../src/services/ad/engine/service_reset.rs), [Docker address request and verification](../../../../src/services/container/docker/launch.rs), [reset recovery test](../../../../src/services/ad/reset_runtime_tests.rs), [reverse-order replacement and retry test](../../../../src/services/container/profiles/real_tests.rs) |
| Stateless hosted A&D | [Image and mount checks](../../../../src/services/container/stateless.rs), [two-team repair and cutover](../../../../src/services/ad/stateless_tests.rs) |
| Kubernetes A&D replacement, image identity on retry, and existing Pod storage | [Pod inspection](../../../../src/services/k8s.rs), [image and storage regressions](../../../../src/services/k8s/retry_tests.rs), [live PVC fixture](../../../../scripts/test-kubernetes-koth-callback.sh) |
| Hosted starter and Kubernetes replacement | [Registration](../../../../src/controllers/edit/ad/patch_starter.rs), [Pod inspection](../../../../src/services/k8s/storage.rs), [player lifecycle](../../../../src/controllers/game/ad/player_kubernetes_tests.rs), [cutover inventory](../../../../docs/deploy/operations.md#stateless-hosted-ad-cutover) |
| Managed checker confinement | [src/services/ad/engine/sandbox.rs](../../../../src/services/ad/engine/sandbox.rs), [src/services/ad/engine/sandbox/](../../../../src/services/ad/engine/sandbox/), [src/services/ad/engine/checker/](../../../../src/services/ad/engine/checker/) |
| Player VPN and worker IP selection | [Server list](../../../../src/models/internal/network.rs), [admin selection and endpoints](../../../../src/services/network_endpoints.rs), [configuration](../../../../docs/reference/configuration.md#player-vpn-and-worker-addresses) |
| VPN owner session, firewall and route policy | [src/services/ad/vpn/](../../../../src/services/ad/vpn/), [src/services/ad/ssh.rs](../../../../src/services/ad/ssh.rs), [worker terminal ownership](../../../../src/services/ad/ssh/worker.rs), [private worker endpoints](../../../../src/services/worker/team_relay.rs), [scripts/check-event-vpn.mjs](../../../../scripts/check-event-vpn.mjs) |
| Capture ownership, evidence and inventory | [src/services/traffic/capture/](../../../../src/services/traffic/capture/), [src/services/traffic/inventory/](../../../../src/services/traffic/inventory/), [src/services/capture_safety.rs](../../../../src/services/capture_safety.rs) |

Same-origin VPN SSH advertises the hub address through
[SSH endpoint selection](../../../../src/services/ad/ssh/endpoint.rs), separate
from the private HTTPS ingress. The VPN INPUT planner permits only the configured
SSH port for current peers after quarantine and capture checks. The firewall
audit detects DNS-only rules, mixed peer generations and unreachable rules.
[Reconciliation](../../../../src/services/ad/vpn/reconcile.rs) includes the SSH
port in its policy fingerprint. The [local guard](../../../../src/services/ad/vpn/kernel_update.rs)
outlives cancelled waiters. [Cursor publication](../../../../src/services/ad/vpn/coordination.rs)
requires the exact [owner session](../../../../src/services/ad/vpn/lease.rs)
to still hold the advisory lock. Exercise [ownership loss](../../../../src/services/ad/vpn/lease_tests.rs)
and the [recovery drill](../../../../tests/load/README.md#network-recovery-drill).

[Worker rollout](../../../../src/services/workload_rollouts.rs) publishes the
[definition and reservation](../../../../src/services/worker_store/workloads/update.rs)
and container handle in the same leased transaction. Keep the proxy and rollout
[readiness predicate](../../../../src/services/worker_store/workloads/ready_session.sql)
aligned. The [restart drill](../../../../tests/load/control-job-shutdown/native.mjs)
uses a real agent, process shutdown and the natural executor lease.

Trusted workers use outbound mTLS and execute supported platform-owned workloads;
participant BYOC is a separate, untrusted boundary using outbound WSS/yamux.
Follow [docs/deploy/workers.md](../../../../docs/deploy/workers.md) for supported backend combinations.
Real confinement depends on Landlock/seccomp/kernel support; a local sandbox
startup failure is an environment limit to verify on a capable runner, never
a reason to silently disable production confinement.

Docker disk quotas use automatic mode: supported hosts enforce writable-layer
limits; other hosts allow launches with an administrator warning. Explicit
`RSCTF_DOCKER_ALLOW_UNBOUNDED_STORAGE=false` (or the worker equivalent) requires
quotas. The [local quota probe](../../../../src/services/container/docker/storage.rs)
verifies overlay2 project quotas using a never-started disposable container.
Connection/permission failures remain errors. [Storage warning browser checks](../../../../tests/visual/storage-quotas.mjs)
cover automatic, enforced, unknown and strict settings plus worker status.

## Persistent and reconstructible state

| State | Authority / ownership |
| --- | --- |
| Users, participation, scores, operations, evidence, worker intent | PostgreSQL; [src/models/data/](../../../../src/models/data/), [src/migrations/](../../../../src/migrations/) |
| Response acceleration and cross-replica notifications | [src/services/cache.rs](../../../../src/services/cache.rs), [src/services/event_bus.rs](../../../../src/services/event_bus.rs); Redis is not the business-data authority |
| One-time credentials, CAS, leases, local secrets | Trace the exact cache API and caller; ordinary response eviction semantics cannot replace credential/coordination semantics |
| Content-addressed local/S3 blobs and references | [src/storage/mod.rs](../../../../src/storage/mod.rs), [src/storage/local_blob_storage.rs](../../../../src/storage/local_blob_storage.rs), [src/storage/s3_blob_storage.rs](../../../../src/storage/s3_blob_storage.rs), [src/services/blob_refs.rs](../../../../src/services/blob_refs.rs) |
| Mutable repositories, checker environments, capture working files | Shared `RSCTF_STORAGE_ROOT`; [src/services/git_sync/](../../../../src/services/git_sync/), [src/services/traffic/](../../../../src/services/traffic/) |
| Docker images, writable layers, logs, final snapshots | Runtime adapter plus [src/services/image_storage.rs](../../../../src/services/image_storage.rs), [src/services/ad/snapshots.rs](../../../../src/services/ad/snapshots.rs) |

For [repository checkers](../../../../src/services/git_sync/reviewed.rs), keep
the [source and revision transaction](../../../../src/services/git_sync/archive.rs)
paired. [Source bytes](../../../../src/storage/source_archives.rs) are cached
per process only. Environments and execution leases still need shared POSIX storage.

For [closed capture objects](../../../../src/services/traffic/inventory/objects.rs),
use [0413](../../../../src/migrations/m0413_capture_objects.sql), the existing
monitor guard and [fenced recovery](../../../../src/services/traffic/inventory/restore.rs).
Keep publication off through the [coordinated upgrade](../../../../docs/deploy/scaling.md#closed-capture-storage).

Trace which owner retains/deletes data before proposing storage savings.
The [anonymous image collector](../../../../src/services/image_storage/dangling.rs)
shares a per-destination build fence with image publication. Its
[Docker and PostgreSQL test](../../../../src/services/image_storage/dangling_tests.rs)
exercises pressure cleanup with pinned image IDs and an interrupted sweep.
S3 blobs alone do not eliminate filesystem rename/flock or shared mounts.
PostgreSQL session advisory-lock users require a direct or session-preserving
connection; inspect the actual lease and pooling setup rather than assuming
transaction pooling preserves ownership. Namespace lifetime and external-session
reconnection must be tested separately from process exit.

## Deployment entry points

- [The launcher](../../../../rsctf) dispatches through [manage.py](../../../../scripts/manage.py).
  [Service discovery and providers](../../../../scripts/rsctf_services.py) handle
  status, doctor, logs and restart for [installation manifests](../../../../docs/deploy/operations.md#installation-manifests).
  A custom manifest can [check a Compose release](../../../../docs/deploy/operations.md#check-a-compose-release)
  against an independent digest, revision, version and intended counts.
  Include every server role. Verify the external health route separately.
  The [source runner](../../../../scripts/dev.mjs) and [guided installer](../../../../scripts/install.sh)
  write profiles. Release maintenance supports basic local-storage installs. Update
  verifies a new bundle, captures a consistent backup and invokes the established
  cutover. Restore uses a fresh Compose project and preserves file ownership.
  [Maintenance regressions](../../../../scripts/test-manage.py) include opt-in
  Docker replica and PostgreSQL restore drills (`RSCTF_MANAGE_DOCKER_TEST=1`).

- [First-run Docker setup](../../../../src/services/bootstrap_admin.rs) generates
  a persistent token for an empty database and shows it in startup logs until setup completes.
  Registration consumes its stored token in the first administrator's transaction.
  `RSCTF_BOOTSTRAP_AUTO=false` disables announcements; Helm supplies its Secret instead.

- [deploy/README.md](../../../../deploy/README.md), [deploy/.env.example](../../../../deploy/.env.example), [deploy/compose.yml](../../../../deploy/compose.yml):
  base services and configuration names. Never copy real secrets into the map.
- The A&D VPN overlays route managed callbacks through the private
  [reporter proxy](../../../../deploy/koth-reporter.Caddyfile). Its reserved service
  address stays separate from the VPN owner's blocked INPUT namespace; only
  capability authentication, context, observation and health reach the owner over
  a private uplink. Only the proxy's exact uplink /32 is trusted for target IPs.
  [The Docker regression](../../../../scripts/test-koth-reporter-proxy.py) tests
  both shipped topologies with a real INPUT fence and HTTP fixture upstream.
- [deploy/compose.roles.yml](../../../../deploy/compose.roles.yml), [deploy/compose.roles.docker.yml](../../../../deploy/compose.roles.docker.yml),
  [deploy/compose.roles.ad-vpn.yml](../../../../deploy/compose.roles.ad-vpn.yml), [deploy/compose.roles.capture.yml](../../../../deploy/compose.roles.capture.yml),
  [deploy/compose.roles.workers.yml](../../../../deploy/compose.roles.workers.yml): supported role overlays.
- [deploy/compose.development.yml](../../../../deploy/compose.development.yml), [scripts/dev.mjs](../../../../scripts/dev.mjs):
  development preview; inspect `--help` and defaults before starting it.
- [charts/rsctf/values.yaml](../../../../charts/rsctf/values.yaml), [docs/deploy/kubernetes.md](../../../../docs/deploy/kubernetes.md),
  [docs/deploy/reverse-proxy.md](../../../../docs/deploy/reverse-proxy.md): Helm, selectors, capabilities and routing.
- [scripts/compose-maintenance-cutover.sh](../../../../scripts/compose-maintenance-cutover.sh),
  [scripts/kubernetes-maintenance-cutover.sh](../../../../scripts/kubernetes-maintenance-cutover.sh): migration cutover; operational
  mutations require the authorized scope and exact release digest.
- [scripts/bootstrap-worker.sh](../../../../scripts/bootstrap-worker.sh), [scripts/bootstrap-worker.ps1](../../../../scripts/bootstrap-worker.ps1),
  [scripts/install-worker.sh](../../../../scripts/install-worker.sh), [scripts/install-worker.ps1](../../../../scripts/install-worker.ps1):
  public/native installer boundaries.

Use [checks-map.md](checks-map.md) for lifecycle evidence and publication gates.
