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

## TryHards finals follow-up

### P0 — Competition fairness and recovery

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
