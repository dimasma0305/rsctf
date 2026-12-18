# TODO

The [improvement rollout](IMPROVEMENTS.md) tracks UI/UX and backend work by
feature. Verify historical findings against the current implementation before
starting a task.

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
