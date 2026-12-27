# Load / stress tests

`npm run admin-network` exercises Admin Settings, worker inventory and live-content
repository status at one fixed iteration/second for 30 seconds, with health on
every iteration. Use a fresh disposable native PostgreSQL database whose name
contains `test`, `acceptance` or `load`, a loopback release server configured with
`RSCTF_NETWORK_IPS=10.77.0.2,10.77.0.3`, and `ADMIN_NETWORK_DISPOSABLE=1`.
Set `RSCTF_LOAD_DATABASE_URL`, `RSCTF_JWT_SECRET`, `TARGET`,
`ADMIN_NETWORK_SERVER_PID`, `ADMIN_NETWORK_POSTGRES_PID` and `SUMMARY_JSON`.
The runner seeds an Admin, an enrolled worker awaiting its first report and a
paused repository. It requires no invalid responses, 5xx or dropped iterations,
p95 below 200 ms and unchanged inventory/settings/competition records. It records
server and PostgreSQL parent CPU/RSS samples. This checks polled reads; it does
not establish VPN UDP reachability, worker mTLS connectivity or production capacity.
Remove the disposable database and its files after verification.

`npm run operational-readiness` exercises the organizer KoTH state and repository
binding list at one fixed iteration/second for 30 seconds, plus `healthz` on every
iteration. Use a disposable loopback release server, a game titled `READINESS-LOAD-*`
with a frozen exclusion for hill 819 (`TargetNotReady`), and a paused binding with
`scanOutcome=PolicyBlocked`. Set `GAME`, `BINDING`, `TARGET`, `PG_CONTAINER`,
`PG_DATABASE`, `RSCTF_JWT_SECRET`, `READINESS_SERVER_PID`, and `SUMMARY_JSON`.
The gate requires zero invalid responses, 5xx, or dropped iterations and p95 below
200 ms. It checks retained round/result/configuration hashes, repository counters,
and duplicate configurations before/after, and records server/PostgreSQL resource
samples. These are regression thresholds, not a production capacity claim.
The [4 November 2026 baseline](REPORT.md#operational-readiness--4-november-2026)
passed 93 requests with zero response/integrity failures and organizer-read
p95 79.77 ms on the release candidate.

Behaviour-mimicking load against a running rsctf stack — to find architecture/
implementation flaws and capacity limits under real concurrency (not just peak req/s).

## Shared instance reopen and retry

Run `npm run shared-open` with `SHARED_OPEN_DISPOSABLE=1` on a disposable
release stack. Use a loopback `TARGET=http://127.0.0.1:8080`, a database
named `rsctf_load` via `PG_DATABASE` and `PG_CONTAINER` or a loopback
`RSCTF_LOAD_DATABASE_URL`, and the isolated stack's usual load fixture
configuration. Set `GAME` and `CHALLENGE` to the numeric IDs of a running,
hidden `SHARED-OPEN-LOAD-*` game and an enabled static shared challenge.
Start one instance before measuring. Use at least 30 eligible disposable
players across two teams with fresh request budgets. Keep the instance,
deployment, host, replica count, data and game settings identical across runs.

The scenario schedules two opens per second for 30 seconds. Each open is
immediately repeated with the same operation ID. It requires 60 receipts,
one unchanged publication and backend, no new launches or lingering owners,
no lease regression and four to seven owner observations. Each observation
is a successful launch or an owner returning an existing publication.
Copied receipts never count. The gate requires zero drops, 5xx or incorrect
responses, p95 below 500 ms for opens and 200 ms for exact-body health checks.

Save separate `SUMMARY_JSON` files for the baseline and candidate. The
adjacent `.integrity.json` records counts and samples database lock waits
every 500 ms. Short waits can fall between samples. Collect daemon operations
and host resource samples alongside both runs. The runner removes its
temporary input file. The event fixture owns instance and database teardown.
Baseline and candidate measurements are pending.

## Live maintenance polling

`npm run competition-maintenance` checks the organizer status poll at a fixed
2 iterations/second for 30 seconds, including `healthz` on every iteration.
The single administrator stays within the existing 150-request/minute budget;
`RATE` accepts 1 or 2 without changing application rate limits.
Run against a release binary on a disposable loopback stack, with `GAME` naming
an event whose title starts with `LIVE-MAINTENANCE-LOAD-`, a retained maintenance
window, and a disposable administrator. Supply the usual `PG_CONTAINER`,
`PG_DATABASE`, `RSCTF_JWT_SECRET`, `TARGET`, and `SUMMARY_JSON` settings.

The gate requires zero 5xx, failed polls, or dropped iterations and status p95
below 200 ms. It compares all retained maintenance windows, rounds, and KoTH
results before and after and rejects duplicate active windows. Sample server
and PostgreSQL CPU/RAM alongside the run. This is a regression budget, not a
throughput or production-capacity claim; use the same fixture and rate for
before/after comparisons.

## Control job fairness

Run `npm run control-job-fairness` from `tests/load` on a disposable Linux
Docker host with a release binary, capacity for two engines and a network owner, the normal
checker confinement prerequisites, Python, k6 and read access to
`/run/docker.pid` and process statistics. Use a dedicated loopback Redis and
a disposable PostgreSQL container. The Docker socket and PostgreSQL port
must belong to this host. All three processes share the same newly created
database, temporary storage and isolated Docker network.

```sh
RSCTF_SHUTDOWN_DISPOSABLE=1 RSCTF_QUEUE_DISPOSABLE=1 \
SHUTDOWN_PG_CONTAINER=rsctf-architecture-pg \
RSCTF_TEST_DATABASE_URL="$DISPOSABLE_POSTGRES_URL" \
RSCTF_TEST_REDIS_URL="$DISPOSABLE_REDIS_URL" \
ARCHITECTURE_RUNTIME_BINARY="$TESTED_RSCTF_BINARY" \
ARCHITECTURE_RUNTIME_SOURCE_REVISION="$TESTED_REVISION" \
SUMMARY_JSON=/tmp/queue-summary.json npm run control-job-fairness
```

The fixture starts 30 stateless services in two hidden games before measuring
replacements. Four real Docker archive builds occupy both build slots and
leave two waiting. A Dockerfile step waits at a fixture-owned barrier.
For 30 seconds the runner schedules one reset and one maintenance job per
second and a build every six seconds. Each event gets 15 resets. Maintenance
uses the real variant eligibility scan with no eligible targets. The runner
inserts already-authorized work directly into its disposable durable queue.
Latency starts at the database insert and excludes HTTP admission, player
cooldowns, VPN and generator execution. Use the player checks separately.

The k6 summary covers both engines and the network owner during the backlog. Each receives five
health requests and two authenticated metrics scrapes per second. Require
exact health responses, unchanged exporter shape, zero drops, errors or 5xx,
health p95 below one second and metrics p95 below 250 ms.
`SUMMARY_JSON.queue.json` holds queue delay, execution and completion
distributions by job type, game and claiming replica, arrival drift, peak
concurrency, oldest queue ages and CPU and memory samples for PostgreSQL,
Docker and all three processes. Per-replica shares can differ. Both games must
make gameplay and maintenance progress before the barrier opens. The run
rejects missing or duplicate receipts, slot overruns, idle replicas,
unexpected runtime mounts, changed addresses and surviving old containers.

There is no recorded performance baseline yet. Use the same fixture revision,
Docker base image, resource limits, data size and host for both binaries.
Retain both summary files per run. Compare per-game reset p95 and p99,
oldest queue ages, CPU and memory at the same verified arrival rate before
considering a change to the deployment-wide limits.

## Architecture runtime gate

`control-job-shutdown.mjs` starts the real production control role and interrupts
active Docker archive builds and A&D resets. It checks readiness withdrawal,
no new claims during drain, graceful completion, and recovery after SIGKILL with
the same operation identity and Docker replacement. It requires root, supported
checker confinement, Docker, Python, loopback disposable PostgreSQL and Redis:

```sh
RSCTF_SHUTDOWN_DISPOSABLE=1 \
SHUTDOWN_PG_CONTAINER=rsctf-architecture-pg \
RSCTF_TEST_DATABASE_URL="$DISPOSABLE_POSTGRES_URL" \
RSCTF_TEST_REDIS_URL="$DISPOSABLE_REDIS_URL" \
ARCHITECTURE_RUNTIME_BINARY="$TESTED_RSCTF_BINARY" \
SHUTDOWN_REPORT=/tmp/rsctf-shutdown-report.json \
node tests/load/control-job-shutdown.mjs
```

The harness creates and removes its own database, internal bridge, build tags
and operation-labelled stateless containers. It checks the exact mount list
before cleanup. It never stops an existing application.
Crash cases assert the live lease is retained, then inject expiry **after the old
process is confirmed dead**. Recovery measurements exclude the production
15-minute lease wait. A reset and a rollout also exhaust the real process drain
deadline while work remains blocked, then recover after injected expiry.
The replacement must report one expired claim, one committed retry success and
zero failed retries for that job kind.

For the longer run, set `SHUTDOWN_LEASE_MODE=natural` on the production control
role in this isolated fixture. Start the replacement immediately after process
death and leave the job and resource leases untouched. The drill compares the
operation, lease owner and original deadline against PostgreSQL every five
seconds until expiry. It records the observed wait, the interval from expiry
to the receipt and the time from process death through observed completion.
Budget 15 minutes per interrupted operation plus startup and verification.
Using `SHUTDOWN_SCENARIO=rollout` limits the run to two such waits.
The rollout cases use real PostgreSQL desired-state changes and inject worker
readiness observations. Run the separate [native worker restart](#native-worker-restart)
fixture to measure agent reconnection.
`SHUTDOWN_SCENARIO=rollout SHUTDOWN_ROLE=development` runs only these control-flow
cases on a host without checker confinement. CI always uses the production control
role, with confinement enabled. VPN traffic needs separate tests.

The same job runs a destructive **disposable-fixture-only** restore drill. It
creates random databases inside the selected PostgreSQL container; it never backs
up or drops an existing application database. Use a matching tested server binary,
a loopback PostgreSQL URL for that container, and explicit acknowledgement:

```sh
RSCTF_RESTORE_DISPOSABLE=1 \
RESTORE_PG_CONTAINER=rsctf-architecture-pg \
RSCTF_TEST_DATABASE_URL="$DISPOSABLE_POSTGRES_URL" \
ARCHITECTURE_RUNTIME_BINARY="$TESTED_RSCTF_BINARY" \
RESTORE_REPORT=/tmp/rsctf-restore-report.json \
node tests/load/restore-drill.mjs
```

It verifies all public table rows, restored account authentication, a nonzero
score, poster/writeup bytes, a private synthetic capture, and mutable working
files. Before backup it evicts the capture's working copy. Check the anonymous
denial and cold and warm monitor downloads on both sides of recovery. The empty
file header exercises correctness only. Missing/corrupted blobs
and an incorrectly signed session must be rejected. The report contains source,
harness, fixture and binary hashes. Recovery time starts with creation of the
replacement database and ends after authenticated reads and score checks.
It includes the peer handshake and excludes deliberate corruption. Compare the
database, storage and working-volume timings separately. This small stopped-writer
fixture cannot predict production recovery time or restore running containers.
Use Linux with Python 3 and Node 22. PostgreSQL client tools run inside the
selected container so `pg_dump` matches the database major version.

Set `RESTORE_STORAGE_BACKEND=s3` with the usual `RSCTF_S3_ENDPOINT`,
`RSCTF_S3_BUCKET`, `RSCTF_S3_ACCESS_KEY` and `RSCTF_S3_SECRET_KEY` for the S3
variant. It accepts only a loopback HTTP test endpoint, writes only random owned
prefixes in an existing disposable bucket, and cleans those objects afterward.
CI runs both plain and versioned restores on a pinned RustFS fixture. The plain
case requires a bucket that has never had versioning enabled. For the history
case use `RESTORE_S3_VERSIONED=1` and a disposable bucket with versioning already
enabled. Grant the fixture read access to bucket versioning, version listing,
read/write/delete of its objects and read/delete of individual versions. The
drill never changes bucket settings. It archives four payloads and two delete
markers in per-key order, removes the originals by exact version, and replays
the archive under a new prefix. The object store assigns new IDs. Removing
an older version must fail the inventory even while the current download is
correct. Cleanup checks for an empty version list.

#### Source archive reads

With a disposable S3-compatible bucket and the application's `RSCTF_S3_*`
configuration, capture both JSON lines from
`scripts/bounded-cargo.sh test --lib source_archive_s3_peer_eviction_delete_and_restore -- --ignored --nocapture`.
The fixture stores a unique 1 MiB object, compares 20 cold and 20 warm
reads with the same client, then tests eviction, deletion and restoration
with independent clients. It reports payload bytes, logical requests and
nearest-rank p50 and p95 in microseconds, excluding setup and warmup.
Each successful bounded load currently uses HEAD and GET. Each size lookup
uses HEAD. Compare actual provider request counts, retries, retained versions,
transfer and billed storage separately. Repeat on a second host and compare
the same backend region and object size before making latency or cost claims.
Use the PostgreSQL repository import fixture for interrupted publication
and recovery from a peer's empty working directory.

#### Cross-host checker recovery

Use two Linux hosts with independent working directories, the same revision
and Python 3 with venv support. Configure the application's S3 variables for
the same **disposable**, strongly consistent bucket. Generate a single fresh
nonce with `openssl rand -hex 16` and set `RSCTF_S3_PREFIX=checker-peer-<nonce>`
on both. Set `RSCTF_RESTORE_DISPOSABLE=1`, `RSCTF_ARCHIVE_SCOPE=multi-host`
and `RSCTF_ARCHIVE_ROLE=publisher` on the first host or `reader` on the second.
Prepare the test binaries in advance with `scripts/bounded-cargo.sh test --lib --no-run`.
Start both within 120 seconds of each other.

```sh
scripts/bounded-cargo.sh test --lib checker_archive_peer_publication_and_recovery -- --ignored --nocapture
```

Retain both successful process results and the JSON timings. The reader
compares the archive byte for byte against its own generated fixture before
preparing a checker. After publisher deletion the cache must reject the
missing archive while the leased checker still runs. Restoration must return a
fresh copy. Both peers compare run-specific Linux boot witnesses. CI uses
`local` scope on one kernel. For multi-host evidence use separate machines
and record their placement independently, since containers may virtualize
boot identifiers. This exercise measures source recovery and a fixed Python
entrypoint. The event sandbox and database publication have separate checks.
Successful peers delete their current objects. Expire the disposable prefix
and all versions after an interrupted or versioned run.

#### Two-host working storage

Use two Linux hosts with the same checkout and UID. Mount a dedicated, private
test directory (mode 0700) on the same RWX filesystem on both. Keep the
coordinator's temporary directory, reports and backups local. Never point the
fixture at live working storage. On both hosts export `RSCTF_RESTORE_DISPOSABLE=1`,
`RESTORE_SHARED_PARENT` (the canonical absolute path on that host), and the same
fresh `RESTORE_SHARED_ID` (32 lowercase hexadecimal digits). Start the peer first.

```sh
python3 -I tests/load/restore-drill/working.py peer
```

Start the Node drill above on the coordinator. The peer needs only the shared
directory and run ID. It checks lock contention and reacquisition, publishes by
rename, and confirms that the original publication survived the restore.
Allow up to eight minutes for each phase to begin and 45 seconds per handshake.
The coordinator removes only its newly created run directory. A reused ID,
changed owner marker or shared Linux boot ID fails the two-host run.
Require `passed: true`, `multiHost: true`, `versioned: true` and both working-storage
observations for combined evidence. With both shared variables absent, CI runs
two local processes and records `multiHost: false`.

#### Runtime and metrics

The required `architecture-runtime` CI job uses the server and test executables
from the same run's Rust job, verifies the source revision, and executes the real
checker launcher as root on Ubuntu 24.04. Missing Landlock/seccomp support fails
the gate; it does not turn the probe into a skip. Native binaries are built on
the same Ubuntu version to preserve libc compatibility.

The runtime fixture checks the authenticated exporter directly on the engine,
network and web processes four times per second for 35 seconds. Inspect
`replica-scrapes` for arrival count, batch p95, sampler advancement, replica
ownership and recovery deltas. A missed arrival, failed authentication,
stale sample, overlapping owner or unexpected series fails the run. The
separate fixed-rate k6 test in `architecture-platform.mjs` uses the same
260-series contract at 100 scrapes per second on one process. Neither fixture
measures client reconnection on a live VPN.

It runs the PostgreSQL import/repository recovery, checker publication/GC,
Docker snapshot teardown, Redis authoritative-operation, and control-job lane
regressions. `architecture-runtime.mjs` then starts real `all`, `control`, and
cooperating `engine`/`network`/`web` processes. These roles start sequentially
because the process fixture shares one network namespace. Deployed containers
have separate namespaces; this fixture does not validate concurrent checker
workloads sharing one namespace. It checks authenticated metrics,
exact `healthz=ok`, readiness withdrawal during SIGTERM, clean exit, duplicate
network-owner rejection, and recovery after terminating the exact PostgreSQL
advisory-lock session. It also pauses the replacement with `SIGSTOP` for twelve
seconds while its PostgreSQL session still holds the lock. On `SIGCONT`, expired
ownership proof must prevent readiness and terminate that process; a fresh
replacement must become ready.

#### Network recovery drill

The privileged process run next pauses both directions of the replacement's
loopback database connection. Only a plain PostgreSQL URL on `127.0.0.1` with
database `rsctf_architecture_test` is accepted. The network process must exit
within 10 seconds. PostgreSQL must still show exactly one ownership lock
and refuse another owner. Once the fixture closes the upstream connections,
the lock must disappear within 5 seconds. Network and web readiness must
recover within 50 seconds of reconnecting. A final graceful handoff has
a 90-second budget. See `partition-exit`, `partition-recovery` and
`graceful-replacement` in `report.json`. The job retains logs and timing with
the binary and source revision for seven days. These targets cover an idle
debug build with VPN disabled.

Run the PostgreSQL ownership regressions serially against the disposable
database. One session gives up its lock but stays connected. A second session
acquires the same lock before the first monitor probe. The first process must
leave the requested generation pending. Check that a valid owner can
acknowledge the same snapshot twice with one counter increment and without
consuming a newer request. The fixture holds all four pool connections during
the first acknowledgment. Cursor publication must finish on the connection
that already holds the reconciliation lock. Include the cursor row lock and
owner check in database latency and waiter comparisons.

Separately, `kernel-routes.log` records the Linux namespace check. The fixture
uses the real input rules and a synthetic listener. It checks denial while
acknowledgement is pending, expiry 16 seconds after the last refresh of a
15-second live member, restoration within 5 seconds of publishing a replacement
acknowledgement, and immediate denial on an emergency drain.
Run the [external client drill](../../docs/deploy/scaling.md#external-client-recovery)
on an isolated deployment before claiming end-to-end recovery.

For a local run, set `ARCHITECTURE_RUNTIME_BINARY` to an absolute executable,
`RSCTF_TEST_DATABASE_URL` to a fresh loopback database named
`rsctf_architecture_test`, and `RSCTF_TEST_REDIS_URL` to disposable loopback Redis,
then run `sudo --preserve-env node tests/load/architecture-runtime.mjs`.
It migrates that database and uses a temporary storage directory; the caller owns
database disposal. `ARCHITECTURE_RUNTIME_RESULTS` selects the evidence directory.
Local kernels without Landlock may explicitly select
`ARCHITECTURE_RUNTIME_PROFILE=development` for the API startup/drain check only;
CI rejects that profile. The runtime fixture uses `CONTAINER_BACKEND=none` with
VPN disabled. Its successful process recovery must not be reported as live VPN
route fencing, worker-workload recovery, or a production recovery-time guarantee.

**Everything is JavaScript.** k6 scripts (`k6/`) generate the HTTP load; Node
orchestrators (`*.mjs`) discover state, spin up/tear down BYOC tunnels, and run the k6
scenarios. Run via npm:

```sh
cd tests/load
      npm run cache-audit    # fixed-rate release component comparison; build instructions below
      npm run admin-lifecycle # destructive, disposable-stack admin acceptance
      npm run admin-dashboard # disposable 100k-submission fixed-rate dashboard read gate
      npm run edit-lifecycle  # destructive, disposable-stack organizer acceptance
      npm run multi-domain    # destructive 2×A&D + 2×KotH isolation/recovery acceptance
      npm run managed-koth    # destructive managed TargetReporter 2k-roster acceptance
      npm run organizer-hubs  # destructive AdminHub + containerExec acceptance
N=60  npm run byoc          # BYOC scale + request flood
      npm run polled-read   # fixed-rate, read-only dominant-endpoint production smoke
      GAME=27 npm run arena-read # bounded public spectator/health acceptance, 2 req/s for 30s
      npm run read-only-websocket-flood # read-only feed inbound-abuse gate
      npm run proxy-traffic-admission # acknowledged line-rate proxy byte-work gate
      npm run monitor-history # fixed-rate bounded monitor history + durable backfills
      npm run monitor-evidence-inventory # fixed-rate traffic + anti-cheat bounded reads
      npm run anticheat-reconciliation # large-history idle + manual/scheduled coalescing
      npm run participation-review # fixed-rate bounded 12k-team organizer review
      npm run details-read  # fixed-rate authenticated challenge-details poll
      npm run challenge-modal-read # bounded detail + solver modal reads
      npm run donations     # fixed-rate, read-only cached donation-feed smoke
      npm run news-feed     # fixed-rate, conditional homepage-feed smoke
      npm run asset-download # fixed-rate ranges + anonymous denial/304 admission
      npm run monitor-exports # fixed-rate bounded monitor XLSX exports + health
      npm run event-security # destructive fixed-rate bounded telemetry/resource comparison
      npm run honeypot-bounds # sampled HTTP flood + optional TCP slow-loris/resource gate
      npm run scoreboard-evidence # isolated fixed-rate canonical FirstSolve query benchmark
      npm run scoreboard-conditional # read-only fixed-rate scoreboard encoding/304 benchmark
      npm run player        # A&D + KotH player poll/submit load
      npm run ad-submit-batch # explicit fixed-rate, max-batch A&D submit micro-harness
      npm run redis-outage  # disposable Redis failure/recovery micro-harness
N=8   npm run image-storage # disposable queued-image first-start burst
N=120 npm run worst-case    # mass BYOC reconnect storm (restarts rsctf)
FLEET=10 npm run worker      # trusted worker create/proxy/destroy + lease gate
FLEET=5  npm run worker-local # isolated current-tree rsctf + native Linux agent
```

### Response-cache component comparison

Build through the bounded wrapper, then run the current map, production response
shards, and Moka in rotated order, three times each. Each six-second run schedules
40,000 operations/s, 80% reads/20% writes, against 16,384 keys with 1 KiB values.
The churn TTL is 60 seconds; the expiry-burst TTL is 100 milliseconds. The runner
holds the shared build lock while measuring. It checks every hit's payload and
that the complete fixed schedule executed.

```sh
scripts/bounded-cargo.sh build --release --manifest-path tests/load/cache-audit/Cargo.toml
SUMMARY_JSON=/tmp/rsctf-cache-audit.json node tests/load/cache-audit.mjs
```

Run these commands from the repository root. `CACHE_AUDIT_RATE` and
`CACHE_AUDIT_SECONDS` change the workload for additional scenarios; keep them equal
across compared runs. Results retain source/binary hashes, CPU, process peak RSS,
hit rate, and full service/scheduled latency distributions. RSS includes the
benchmark's sample buffers. This harness does not exercise HTTP, Redis or Docker;
use the existing HTTP/outage scenarios for those integration gates.

The managed TargetReporter gate is documented in
[managed-koth.md](./managed-koth.md). It is the isolated acceptance path for a
real Leaderboard KotH challenge; the generic lifecycle remains the compatibility
gate for the legacy external observer contract.

Requires `k6`, `node`, and `docker exec <PG>` / `docker` access; the stack up with a
running game (default `GAME=10`, BYOC challenge `CID=68`). BYOC runs require at least
`N` distinct Accepted participations; the harness fails before spawning when fewer are
available rather than fabricating participation IDs that production authorization rejects.

### Read-only WebSocket admission

The WebSocket gate drives raw and SignalR attack feeds at a fixed connection
arrival rate. It distinguishes the exact 64-KiB application boundary from a
one-byte-oversized transport rejection, covers burst and sustained frame quotas,
and checks exact `healthz` on an independent lane. Preflight probes also cover an
invalid handshake, the 128-connection client ceiling and permit reuse, and the
90-second idle close. A tagged notice is created, observed over SignalR during the
flood, and deleted before the gate exits.

```sh
READONLY_WS_FLOOD_ACK=1 WEBSOCKET_GAME=92001 RATE=20 DURATION=30s \
  SUMMARY_JSON=/tmp/read-only-websocket-flood.json npm run read-only-websocket-flood
```

It refuses a non-live or hidden event and any non-loopback target. Run it against
an isolated local stack: the runner samples the exact `RSCTF_CONTAINER` and fails
when its CPU or memory exceeds the configured bounds.

### Proxy traffic admission

This gate opens authenticated platform-proxy streams at a constant arrival rate and
writes bounded maximum-size frames on each established stream. It accepts only a normal
close or the stable proxy-traffic policy close, while an independent lane requires an
exact, responsive `healthz`. Point `TARGET` at the load balancer to exercise shared
Redis byte credits and PostgreSQL live-session leases across replicas. The stream lane
varies `X-Forwarded-For`; configure the disposable load balancer's address in
`RSCTF_TRUSTED_PROXY_CIDRS` when exercising independent source buckets. Without that
trust configuration, rsctf correctly ignores the header and the run exercises a
many-account, single-NAT source bucket instead.

Prepare a mode-`0600` JSON file containing between 1 and 512 real disposable endpoint
objects. For the normal WSRX path, `url` is the complete scoped URL returned after
capability minting, including `?capability=...`, for example
`{"url":"wss://.../api/proxy/CONTAINER?capability=REDACTED"}`. Do not put that proxy capability in an
`Authorization` header: it is query-bound. A fixture deliberately exercising ordinary
session authentication may instead provide an optional `bearerToken` or exact
`sessionCookie` (`RSCTF_Token=...`) alongside the uncredentialed URL. Every endpoint
must use the same origin as `TARGET`; the runner rejects unauthenticated or duplicate rows, symlinks,
oversized files, unacknowledged traffic, and remote targets without an exact-origin
acknowledgement. It also verifies that the credential fixture is byte-identical after
the run. The maximum accepted schedule is one hour, 512 arrivals per second, and 4,096
VUs, so a typo cannot create unbounded local work.

```sh
PROXY_TRAFFIC_LOAD_ACK=1 \
PROXY_TRAFFIC_ENDPOINTS_FILE=/tmp/proxy-traffic-endpoints.json \
RATE=2 FRAME_BYTES=65536 FRAME_INTERVAL_MS=10 STREAM_MS=10000 DURATION=30s \
SUMMARY_JSON=/tmp/proxy-traffic-admission.json npm run proxy-traffic-admission
```

For a non-loopback target, also set `ALLOW_REMOTE_PROXY_TRAFFIC_LOAD` to the exact
HTTP(S) origin of `TARGET`. The acceptance baseline is zero server 5xx, health failures,
and dropped arrivals; fewer than 0.1% handshake or unexpected-close failures; health
p95 below 800 ms; and handshake p95 below 3 seconds. A valid byte-budget rejection is
counted separately as `proxy_budget_closes`, and an HTTP 429 carrying a positive
`Retry-After` is counted as `proxy_admission_rejections`; neither is a transport
failure. Retain the full `SUMMARY_JSON` distribution and application/PostgreSQL CPU
and RAM samples from the same fixture, host, replica count, rate, and duration for
before/after claims.

### Admin dashboard aggregates

The focused dashboard gate seeds a tagged neutral submission history into an explicitly
disposable database, exercises the summary, all four trend ranges, and the three
activity feeds at a fixed arrival rate, then deletes every tagged row. Its PostgreSQL
account must be allowed to use transaction-local `session_replication_role=replica`;
this prevents disposable rows from enqueueing immutable anti-cheat evidence and makes
exact cleanup possible without weakening production triggers. The gate also requires
an Admin token (or a local Admin plus `RSCTF_JWT_SECRET`), exact healthy responses,
fixed trend bucket counts, at most five popular games, at most ten activity rows,
zero 5xx/dropped arrivals, and a responsive `healthz`:

```sh
ADMIN_DASHBOARD_DISPOSABLE=1 SUBMISSION_ROWS=100000 RATE=1 DURATION=30s \
  RSCTF_LOAD_DATABASE_URL=postgresql://postgres:postgres@127.0.0.1/rsctf_load_test \
  SUMMARY_JSON=/tmp/admin-dashboard.json npm run admin-dashboard
```

The database name must contain `test`, `acceptance`, or `load`; a non-loopback
target additionally requires `ALLOW_REMOTE_ADMIN_DASHBOARD` to equal the exact
origin. Use identical row count, rate, duration, host, and summary settings for a
before/after comparison. Retain the first reportable distributions alongside
application/PostgreSQL resource samples in `REPORT.md`; do not compare peak rps.

### Bounded monitor history

`monitor-history` is read-only and requires a selected game with at least 10,000
cursor-backed events and 10,000 cursor-backed submissions. It holds a fixed arrival rate across
zero, minimum, maximum, oversized, literal-wildcard, and long-search history pages,
plus event and submission cursor-only checkpoints and one/max/oversized reconnect
backfill pages:

```sh
MONITOR_HISTORY_GAME=17 RATE=1 DURATION=20s npm run monitor-history
```

Its baseline gate is zero 5xx, 429, invalid responses, duplicate event/submission
IDs or cursors, non-ascending backfill cursors, oversized bodies, row-limit violations, or dropped
iterations, with p95 below 800 ms. Use a
disposable/local stack when raising `RATE`; the Query policy deliberately limits
sustained work per monitor identity.

### Traffic and anti-cheat monitor inventory

`monitor-evidence-inventory` holds one arrival schedule across traffic challenge,
team, and file cursor pages plus the anti-cheat incident page/delta, cached report,
event evidence, pair comparison, and one real PCAP's bounded flow summary/filter/detail
contract. The runner tries at most eight of the smallest indexed PCAPs within the
256 MiB inspector limit and seeds one TCP summary before load; empty, stale, or malformed
captures do not become synthetic fixtures. It requires a prepared real-filesystem/PostgreSQL
fixture (by default 20 capture challenges, 500 capture buckets, 5,000 indexed PCAPs,
1,000 flag-sharing incidents, and 5,000 suspicion events) and at least four disposable
Monitor/Admin identities:

```sh
MONITOR_EVIDENCE_GAME=92001 RATE=4 VUS=32 DURATION=30s \
  SUMMARY_JSON=/tmp/monitor-evidence-inventory.json npm run monitor-evidence-inventory
```

The gate rotates identities and source IPs to measure bounded work instead of one
limiter bucket. It also issues rapid concurrent valid flow filters, requires the last
(newest) peer filter to win semantically, sends one invalid regex, and binds detail to
the seeded `snapshotVersion`, `flowId`, and `connectionPort`. It rejects pages over 100
rows, duplicate or unstable incident IDs, oversized bodies, malformed drill-downs,
unexpected 5xx/429 responses, dropped arrivals, and any admitted-busy `503` without a
numeric `Retry-After`. A separate fixed-rate probe requires the exact `healthz` body
`ok` with p95 below 500 ms. The runner also samples the configured
Docker application/PostgreSQL containers and PostgreSQL I/O counters once per second,
then fails on excessive task/thread, memory, block-I/O, block-read, or temporary-I/O
growth. Override `MONITOR_EVIDENCE_RESOURCE_CONTAINERS`, `MAX_MEMORY_DELTA_MIB`,
`MAX_TASK_DELTA`, `MAX_BLOCK_IO_DELTA_MIB`, `MAX_PG_BLOCK_READ_DELTA`, or
`MAX_PG_TEMP_DELTA_MIB` for a documented fixture. Resource evidence is written beside
`SUMMARY_JSON` (or to `RESOURCE_JSON`); the runner deliberately does not fabricate
PCAP files. It also counts regular PCAPs below `/data/files/capture` inside the
application container; set `MONITOR_EVIDENCE_CAPTURE_ROOT` when the prepared stack
mounts the capture root elsewhere.

### Incremental anti-cheat reconciliation

`anticheat-reconciliation` requires an active disposable game with at least 5,000
completed/outstanding evidence-history rows and two Admin accounts. It first waits for
the durable reconciliation queue to become clean, advances one explicitly acknowledged
generation, and races 16 unique manual operation IDs from the two operators against the
scheduled reconciler. Every operation must alias one control job and the reconciliation
state must record exactly one effective pass.

It then holds public scoreboard reads and exact `healthz` checks at fixed arrival rates
for at least 35 seconds. No evidence is added in this phase. The queue generation,
source cursors, job/operation counts, attempts, and last-started timestamp must remain
unchanged, proving that a large but idle history causes no scheduled detector pass.
The runner samples application/PostgreSQL CPU and memory, runtime tasks, PostgreSQL
client-pool occupancy, active/idle-in-transaction/waiting backends, longest transaction,
and block/temp-I/O counters once per second. Defaults reject a container above 400% CPU,
more than 40 database clients or active clients, any idle-in-transaction client, more
than 16 waiting clients, a transaction over 30 seconds, 100,000 block reads, or 64 MiB
of temporary I/O. Document fixture-specific overrides with `MAX_CPU_PERCENT`,
`MAX_PG_CONNECTIONS`, `MAX_PG_ACTIVE_CONNECTIONS`,
`MAX_PG_IDLE_IN_TRANSACTION`, `MAX_PG_WAITING_CONNECTIONS`,
`MAX_PG_LONGEST_TRANSACTION_SECONDS`, `MAX_PG_BLOCK_READ_DELTA`, and
`MAX_PG_TEMP_DELTA_MIB`. The gate mutates one disposable queue generation and therefore
fails closed without an exact acknowledgement:

```bash
cd tests/load
GAME=10 ANTICHEAT_RECONCILIATION_STRESS_ACK=game:10 \
  DURATION=65s RATE=20 SUMMARY_JSON=/tmp/anticheat-reconciliation.json \
  npm run anticheat-reconciliation
```

For a remote origin, also set
`ALLOW_REMOTE_ANTICHEAT_RECONCILIATION_STRESS` to the exact `TARGET` origin.

### Bounded participation review

`participation-review` is read-only and requires a disposable/local event with at
least 12,000 participation rows plus one authorized game manager or Admin. It rotates
through default, maximum, tail, status, division, literal-search, and lazy roster-detail
reads while probing exact `healthz` independently:

```sh
PARTICIPATION_REVIEW_GAME=92001 RATE=2 DURATION=30s \
  RSCTF_LOAD_DATABASE_URL=postgresql://postgres:postgres@127.0.0.1/rsctf_load_test \
  SUMMARY_JSON=/tmp/participation-review.json npm run participation-review
```

The gate rejects an oversized page, any undeclared/PII summary field, an undeclared
detail field, 5xx, 429, invalid bodies, health failures, or dropped arrivals, and keeps
read p95 below 1 second. A non-loopback target additionally requires
`ALLOW_REMOTE_PARTICIPATION_REVIEW` to equal the exact origin. Retain the first live
fixed-rate distributions and matching application/PostgreSQL resource samples in
`REPORT.md` during the final performance gate; this contract-only batch does not claim
an unmeasured runtime baseline.

### Bounded event-security telemetry

Run this only against an explicitly acknowledged disposable event with one live
event-VPN peer and telemetry enabled:

```sh
EVENT_SECURITY_STRESS_ACK=1 GAME=92001 RATE=2 ROWS_PER_BATCH=256 \
  DURATION=60s SUMMARY_JSON=event-security.json npm run event-security
```

The Node orchestrator runs equal-rate empty-control and aggregate-ingest phases,
samples rsctf/PostgreSQL CPU and RSS once per second, verifies exact `/healthz`,
and fails on 5xx responses, invalid response bodies, dropped arrivals, or a
logical quota breach. It measures the bounded aggregate API/SQL path; it does
not retain packet payloads, DNS names, public IP addresses, or flag plaintext.
The current fixed-rate acceptance numbers and artifact hashes are retained in
[REPORT.md](./REPORT.md#bounded-event-security-telemetry-fixed-rate-acceptance--20-august-2026).

### Bounded honeypot telemetry

`honeypot-bounds` holds an unauthenticated decoy flood at a fixed arrival rate
while independently probing the exact `healthz` body. It requires an explicit
acknowledgement because sampled observations are persisted. The runner rejects
any response distinguishable from the ordinary decoy 404, dropped arrivals,
unbounded aggregate rows or stored fields, excessive memory/task growth, or a
health latency regression. It also samples configured-container CPU and PostgreSQL
client-pool/activity/block/temp-I/O once per second and applies the same default CPU
and database ceilings documented for incremental anti-cheat reconciliation above.
`HONEYPOT_RESOURCE_CONTAINERS` must retain the configured application and PostgreSQL
container names so an override cannot silently omit either required resource sample.
Set `HONEYPOT_TCP_PORT` to one configured protocol decoy to add 256 silent sockets
and require all of them to close within the absolute connection deadline.

```sh
HONEYPOT_STRESS_ACK=1 RATE=512 VUS=64 DURATION=20s \
  HONEYPOT_TCP_PORT=2222 SUMMARY_JSON=/tmp/honeypot-bounds.json \
  npm run honeypot-bounds
```

Remote runs additionally require `ALLOW_REMOTE_HONEYPOT_STRESS` to equal the
exact target origin. Keep rate, duration, source count, replica set, and Docker
resource-container list identical for before/after comparisons.

### Donation feed

The public donation feed is deliberately small and cached. The provider adapter
walks every declared support-history page with a 25-row provider limit, then
publishes only the aggregate summary, 10-row leaderboard, and 20 latest public
messages. This read-only scenario holds a fixed request rate, verifies the
complete-history summary and ranking bounds, rejects sensitive provider fields,
and checks exact health before and after the run:

```sh
DONATIONS_STRESS_ACK=1 TARGET=https://ctf.example RATE=2 DURATION=30s \
  SUMMARY_JSON=/tmp/donations.json npm run donations
```

The public-safe default stays below the anonymous-IP admission budget. A higher
single-source rate is expected to receive HTTP 429 after that budget is spent;
use an isolated stack with an explicitly raised admission limit when measuring
the cache above 2 requests/s. Use the same rate and duration when comparing
releases. Sample the application and PostgreSQL containers with
`docker stats --no-stream` during both runs; compare CPU at the held rate, never
peak requests per second.

### Homepage news feed

The public homepage feed is capped at 20 projected rows and exposes a stable weak
ETag. This scenario seeds that validator once, then holds a fixed conditional-request
rate and requires every unchanged response to be HTTP 304 with an empty body. It also
checks exact health before and after the run:

```sh
NEWS_FEED_STRESS_ACK=1 TARGET=https://ctf.example RATE=2 DURATION=30s \
  SUMMARY_JSON=/tmp/news-feed.json npm run news-feed
```

Use the same retained post history, rate, and duration for before/after comparisons.
The public-safe default stays below the anonymous-IP admission budget; higher rates
belong on an isolated stack with the admission limit configured for the test.

### Monitor spreadsheet exports

Run this read-only scenario against a quiescent event so the PostgreSQL and XLSX
row counts remain identical before and after the load. It downloads and inspects
both workbook types, then holds a fixed export arrival rate while probing exact
`/healthz`. Local runs also sample replica RSS and task/thread counts; HTTP 429
and 503 are accepted only with a positive `Retry-After` header.

```sh
MONITOR_EXPORT_STRESS_ACK=1 GAME=92001 MONITOR_TOKEN=<monitor-jwt> \
  RATE=2 VUS=4 DURATION=30s \
  SUMMARY_JSON=/tmp/monitor-exports.json \
  RESOURCE_JSON=/tmp/monitor-exports-resources.json \
  npm run monitor-exports
```

The runner fails on a missing/duplicate worksheet row, a response outside the
200/429/503 contract, an export timeout, dropped arrivals, health p95 above 500
ms, a health failure, or resource growth beyond the declared bounds. Remote
targets additionally require `ALLOW_REMOTE_MONITOR_EXPORT_STRESS` to equal the
exact origin and explicit `EXPECTED_SCOREBOARD_ROWS` / `EXPECTED_SUBMISSION_ROWS`.
Use the same event snapshot, rate, duration, and host for release comparisons.

### On-demand image storage

`image-storage` targets one explicitly prepared, disposable challenge that is
live, enabled, archive-backed, `Queued`, and has no existing runtime. It selects
one current player from each of `N` distinct participations, schedules all first
starts at a fixed arrival rate over one second, and probes `/healthz` throughout
the build. The run fails unless rsctf publishes exactly one `RuntimeStart` build,
all player starts succeed, each participation receives a running container, the
ownership lease is stamped, and there are no dropped arrivals or 5xx responses.
It then makes the installation's durable image-cleanup schedule due and starts a
second fixed-arrival probe while the independently supervised pass runs. The
runner requires one new durable start/finish, a cleared lease, an advanced
15-minute cadence, at most 32 claimed candidates, coherent scanned/removed/backlog
counts, no schedule error, and an unchanged cadence across later 30-second
scheduler ticks. `/healthz` and resource sampling stay active throughout; set
`IMAGE_STORAGE_SKIP_CLEANUP=1` only when testing the build half in isolation.

```sh
IMAGE_STORAGE_STRESS_ACK=1 GAME=92001 CID=92002 N=8 \
  SUMMARY_JSON=/tmp/image-storage.json \
  RESOURCE_JSON=/tmp/image-storage-resources.json \
  npm run image-storage
```

To cover event-closeout responsiveness, provide an already-ended disposable A&D
fixture with at least one round. The cleanup-phase k6 run then reads its final A&D
scoreboard at the same fixed rate and fails on any non-200 response, 5xx, dropped
arrival, or p95 above one second:

```sh
IMAGE_STORAGE_STRESS_ACK=1 GAME=92001 CID=92002 \
  IMAGE_STORAGE_CLOSEOUT_GAME=92003 IMAGE_STORAGE_CLOSEOUT_ACK=92003 \
  EXPECTED_CLEANUP_BACKLOG_MIN=1000 npm run image-storage
```

A genuinely stuck Docker daemon is not induced by this harness: pausing or killing
the host daemon would make exact cleanup unsafe. For an externally configured,
disposable Docker fault proxy that delays `df`, prune, list, or inspect calls, opt
in with `IMAGE_STORAGE_HUNG_DOCKER_ACK=external-fault-proxy` and set
`EXPECTED_CLEANUP_MIN_MS` to the injected lower bound. The probe runs for 125
seconds, accepts only a timeout/deadline/budget failure (or a bounded successful
pass), and still enforces health and optional closeout thresholds. The harness
never installs, starts, or removes the proxy itself.

The runner does not create or rewrite the challenge and refuses an ambient
remote target. A remote disposable target additionally requires
`ALLOW_REMOTE_IMAGE_STORAGE_STRESS` to equal its exact origin. Use the same
fixture, `N`, and Docker host for before/after comparisons; compare sampled CPU,
RAM, free bytes, and `image_start_ms` percentiles at that held arrival schedule.

#### Docker proxy comparison

Use two fresh, hidden `PROXY-LINK-LOAD-` events on one disposable Linux host.
Use the same release binary, proxy overlay, Docker configuration, challenge
archive, two eligible teams, storage, CPU limits and image-cache state.
Keep event VPN, sharing and capture off. Use PlatformProxy and the same
volume-free Jeopardy image in both runs. Choose an image that starts
without outbound access so both network modes can reach the same ready state.
Set an instance lifetime longer than the health window
but short enough for natural expiry and reaping within 15 minutes. The host
must expose the local default Docker socket, `/run/docker.pid`, process
statistics and `nf_conntrack_count`. Avoid unrelated workloads.

Run the image-storage workload above with `N=2`, a loopback IPv4 target,
`IMAGE_STORAGE_SKIP_CLEANUP=1` and distinct summary and resource files.
Use `IMAGE_STORAGE_PROXY_ROUTE=published` for Open networking and
`IMAGE_STORAGE_PROXY_ROUTE=link` for Isolated networking. Both runs issue two
starts in one second and probe health at the same fixed rate. For a larger
trial provision one link per simultaneous workload first. The observer accepts
up to 32 arrivals. Leave Docker's userland proxy setting unchanged across runs.

Compare `image_start_ms` including first-demand build time, health, throughput,
RSCTF and PostgreSQL CPU and memory, filesystem growth, `samples[].host.daemon`,
process counts, Docker proxy counts and connection tracking. The observer
checks the exact publication receipts, Docker bindings, declared ports,
link names and shared proxy identity. It waits for
ordinary expiry, requires no surviving instances or workloads and checks that
each link retains only its original owner. The comparison does not exercise authenticated
stream delivery. Run the proxy traffic checks separately. No baseline has
been measured for this pilot.

## Layout

```
tests/load/
  lib.mjs           shared: config, docker/psql shells, JWT + BYOC-token minting, discovery, k6 runner
  byoc-agents.mjs   BYOC tunnel fleet: seed rows, start/stop N relay agents, list listeners
  fixtures.mjs      materializes the exact checker + shared flag service used by lifecycle
  admin-fixtures.mjs focused SQL, HTTP, Docker-image, CSR, and recovery helpers for admin acceptance
  admin-lifecycle.js admin catalog, response contracts, and target-safety rules
  admin-lifecycle.mjs destructive disposable admin lifecycle (npm run admin-lifecycle)
  admin-dashboard.js bounded dashboard/trend/activity response contracts
  admin-dashboard.mjs tagged large-history fixture and cleanup (npm run admin-dashboard)
  edit-lifecycle.js exact `/api/edit` catalog + wire validators
  edit-lifecycle.mjs future/A&D/KotH organizer lifecycle (npm run edit-lifecycle)
  multi-domain-acceptance.js pure two-service/two-hill isolation contracts
  multi-domain-acceptance.mjs focused multi-domain acceptance (npm run multi-domain)
  organizer-hubs.js pure SignalR, topology, and response contracts
  organizer-hubs.mjs destructive AdminHub/containerExec lifecycle (npm run organizer-hubs)
  player-model.js   deterministic competitive player profiles and A&D/Jeopardy/KotH decisions
  combined-scoreboard.js pure Overall-board normalization contract validator
  team-clients.mjs  one WireGuard+k6 container per team, plus verified teardown
  observe.mjs       read-only health/resource/evidence sampler for long event runs
  cheat-acceptance.mjs isolated small anti-cheat acceptance for a fresh CI database
  cheat-event.mjs   retained anti-cheat drill: deterministic offenders + clean controls
  polled-read.mjs   read-only broad-token fixed-rate polling smoke
  monitor-history.mjs read-only bounded history/event+submission backfill acceptance
  realtime-recovery-model.js deterministic browser backfill request ceiling
  asset-download.mjs fixed-rate range/resume delivery benchmark
  monitor-exports.mjs bounded XLSX row-integrity/resource acceptance
  monitor-export-model.js shared export response and row-bound contracts
  participation-review.mjs read-only 12k-team organizer review acceptance
  participation-review.js bounded PII-free page and lazy-detail contracts
  event-security.mjs fixed-rate control-vs-telemetry CPU/RAM/storage benchmark
  news-feed.mjs     fixed-rate conditional homepage-feed benchmark
  asset-download-model.js shared asset-path and deterministic range rules
  scoreboard-evidence.mjs isolated accepted-history versus FirstSolves DB benchmark
  scoreboard-conditional.mjs read-only standard/KotH encoding, validator, CPU/RAM benchmark
  player.mjs        → runs k6/player.js         (npm run player)
  proxy-traffic-admission.mjs → bounded authenticated proxy byte-work gate
  ad-submit-batch.mjs → runs k6/ad-submit-batch.js (npm run ad-submit-batch)
  redis-outage.mjs  → stops/restores one acknowledged disposable Redis + runs k6/redis-outage.js
  image-storage.mjs → validates a queued fixture + runs k6/image-storage.js
  byoc.mjs          → runs k6/byoc-requests.js  (npm run byoc)
  worst-case.mjs    → reconnect-storm harness   (npm run worst-case)
  worker-plane.mjs  → trusted worker lifecycle  (npm run worker)
  worker-plane-local.mjs → isolated native-agent acceptance wrapper (npm run worker-local)
  k6/
    admin-lifecycle.js fixed-rate admin reads, SignalR connection, replica/control health
    admin-dashboard.js fixed-rate bounded dashboard/trend/activity reads plus health
    edit-lifecycle.js  fixed-rate organizer reads across future/A&D/KotH fixtures
    organizer-hubs.js  fixed-rate privileged negotiate, WebSocket, and exec traffic
    polled-read.js     one read per iteration across the dominant polled endpoints
    monitor-history.js one bounded history, event checkpoint/backfill, or submission checkpoint/backfill read per iteration
    scoreboard-conditional.js conditional standard/KotH spectators at a fixed arrival rate
    asset-download.js  fixed-rate ranges, rotating unknown hashes, public 304s, and health
    monitor-exports.js fixed-rate monitor exports plus independent health arrivals
    participation-review.js fixed-rate bounded organizer review plus independent health arrivals
    event-security.js  fixed-rate empty-control and aggregate sensor-ingest phases
    news-feed.js     fixed-rate conditional homepage-feed reads
    player.js         A&D + KotH player: poll format/Overall boards, tokens/state, submit flags
    proxy-traffic-admission.js fixed-rate maximum-frame proxy streams plus health
    ad-submit-batch.js fixed-rate 100-entry repeated/distinct A&D submit batches
    redis-outage.js   fixed-rate malformed requests while Redis is unavailable
    image-storage.js  fixed-rate first-demand build burst + continuous health probes
    byoc-requests.js  flood BYOC tunnel listeners
    worker-plane.js   fixed-rate trusted-worker TCP proxy streams + health polls
    team-event.js     one isolated, VPN-connected player process per team
    cheat-event.js    stolen flags, bot-like wrong submissions, honeypot probes, controls
  test/
    *.test.mjs        Node unit and regression tests for the load harness
    fixtures/         subprocess fixtures used only by those tests
```

The player scenario records separate trends for the main, A&D epoch, KotH, and Overall
boards, plus A&D State, A&D Targets, KotH timeline, token, and State. The
lifecycle scenario also keeps every official `/Ad/Scoreboard` poll in the
separate `ad_epoch_board_ms` trend and validates the challenge-count-weighted Overall formula.
This prevents one blended distribution from
hiding which endpoint changed. The standalone player scenario uses a constant
arrival rate (`RATE`, default `VUS/2` iterations/s). Board trends accept valid
HTTP 200 responses; the A&D epoch trend additionally requires a semantically
valid started board. The run fails if the frozen roster has fewer than two teams.

`polled-read` is safe for an explicitly selected production fixture: it performs
no submissions or mutations and uses at least 100 disposable load-test accounts
so the held rate measures the read path instead of exhausting one account's
query bucket. One iteration is exactly one HTTP request. Supply both game IDs:

```sh
TARGET=https://ctf.example JEO_GAME=162 AD_GAME=163 RATE=300 \
  DURATION=60s npm run polled-read
```

Endpoint/account selection uses k6's scenario-wide iteration number. Every
endpoint visits the full account cohort once per complete cycle, independently
of VU scheduling or common factors in the endpoint/account counts. The former
stride-based selection could restrict an endpoint to 50 of 400 accounts and
hit its real query quota. Do not disable rate limits to compensate for an
unbalanced workload; zero 429 responses and zero dropped iterations remain
mandatory. The exhaustive selection regression is
`test/polled-read-selection.test.mjs`.

`scoreboard-conditional` focuses on the maximum-roster standard and KotH
fixtures. Each VU retains the validator returned by each authorized endpoint,
advertises Brotli/gzip, and sends `If-None-Match` on later polls. The gate accepts
only compressed 200 or empty 304 responses, requires the ETag/version on both
and an exact encoded `Content-Length` on 200, then reports encoded bytes, JSON
parse time, 304 ratio, latency, dropped arrivals, and sampled application/PostgreSQL
CPU and RAM. It is read-only and uses a broad
disposable-user cohort; use the same fixture, rate, VUs, duration, and container
set for before/after comparisons. The runner caps the direct and orchestrated
scenario at 2,000 requests/s, 500 preallocated VUs, 4,000 credentials, and ten
minutes so retained samples and accidental load stay bounded.

```sh
TARGET=https://ctf.example STANDARD_GAME=162 KOTH_GAME=163 RATE=200 \
  VUS=100 DURATION=60s SUMMARY_JSON=/tmp/scoreboard-conditional.json \
  npm run scoreboard-conditional
```

The k6 summary is written to `SUMMARY_JSON`; resource samples are written beside
it as `SUMMARY_JSON.resources.json`. Override `SCOREBOARD_RESOURCE_CONTAINERS`
with a comma-separated list when the selected stack uses different container
names.

`details-read` is the focused companion for the authenticated ten-second player
challenge poll. It uses only accepted-participation users from the selected event,
checks exact health before and after, and verifies that `challengeCount`, the visible
challenge IDs, and the caller's solved projection agree. It performs no mutations:

```sh
TARGET=https://ctf.example GAME=162 RATE=10 DURATION=30s \
  SUMMARY_JSON=/tmp/details-read.json npm run details-read
```

Set `REQUIRE_FIXED_PROJECTION=0` only when collecting a before-fix baseline; the
projection mismatch remains visible in the exported metric but does not fail that
baseline run.

`challenge-modal-read` opens the real challenge-detail and compact solver-page
reads as one fixed-rate cycle. It discovers the enabled challenge with the largest
solver roster, caps the visible solver response at 20 rows/64 KiB, and fails on
non-JSON, authorization, 5xx, dropped-iteration, or pagination-contract errors.
Each resource carries a bounded support identifier and requires the server to echo
it, proving a failing browser request can be correlated with its redacted request
span without logging a credential or raw URL.
It performs no mutations:

```sh
TARGET=https://ctf.example GAME=162 RATE=10 DURATION=30s \
  SUMMARY_JSON=/tmp/challenge-modal-read.json npm run challenge-modal-read
```

`scoreboard-evidence` isolates the database work behind a Jeopardy scoreboard
cache fill. Its default disposable fixture contains 100 teams, 20 challenges,
20 accepted-history rows per solve, and one canonical `FirstSolves` row per
team/challenge. The Node runner drives both query shapes through PostgreSQL 18
`pgbench` with the same pinned arrival schedule, captures every transaction
latency, samples PostgreSQL CPU/RAM only inside the measured windows, and then
removes its schema and temporary files. It refuses the production database
container unless an explicit destructive-test acknowledgement is supplied.

```sh
SUMMARY_JSON=/tmp/scoreboard-evidence.json npm run scoreboard-evidence
```

`RATE`, `DURATION`, `WARMUP`, `VUS`, `TEAMS`, `CHALLENGES`, and
`ACCEPTED_PER_SOLVE` are bounded and configurable. `SCOREBOARD_BENCH_PG`,
`SCOREBOARD_BENCH_USER`, and `SCOREBOARD_BENCH_DATABASE` select the disposable
PostgreSQL target. This is a focused SQL scalability comparison; use
`polled-read` and `lifecycle` for HTTP and whole-event acceptance.

`asset-download` measures asset authorization and delivery at fixed arrival
rates. In parallel it sends exact authenticated ranges, rotating anonymous
unknown hashes, anonymous public `304` revalidations, and independent health
probes. It fails on malformed ranges, unexpected authorization results,
non-retryable 5xx responses, missing `Retry-After`, unhealthy probes, or dropped
iterations. Use the same attachment, rates, duration, and host for before/after
data:

```sh
TARGET=https://ctf.example \
ASSET_URL=/assets/<sha256>/challenge.zip \
RATE=20 UNKNOWN_RATE=32 CONDITIONAL_RATE=20 \
RANGE_BYTES=1048576 DURATION=30s \
SUMMARY_JSON=/tmp/asset-download.json npm run asset-download
```

For a disposable Redis instance, record distinct `assetgate:v2:*` and
`assetgate-generation:v2:*` keys during the run using incremental `SCAN`.
Each namespace has at most 4,096 keys, including during invalidations.
After stopping traffic, discovery values expire in two seconds and generation
tokens in five minutes. During a rolling upgrade the old keys expire on their
original schedules after the last old replica stops. Compare cold and hot
PostgreSQL queries, storage reads, denied responses and retry rates with the
same fixture. Repeat with the disposable cache disconnected and restored.

Scrape each serving replica before and after the same measurement interval.
Use the [asset counters](../../docs/deploy/monitoring.md) to distinguish exact
cache matches, admitted SQL attempts, unavailable responses and storage reads.
Take deltas per replica before summing, and repeat an interval if a process
restarts. For example, the discovery query rate across replicas is
`sum(rate(rsctf_asset_gate_queries_total[1m]))` for a one-minute window
entirely inside a sustained run. Record PostgreSQL statements, object-store
reads and bytes separately on both builds. Keep missing counters on an older
baseline marked unavailable. A local generation read on older replicas can
reuse an obsolete token until expiry. Repeat the invalidation check once all
replicas use the shared generation.

The runner reads the referenced size, accepted-participant security stamps, and
one real public avatar/poster/branding hash from the selected PostgreSQL
container. It keeps generated tokens in a mode-0600 temporary file and removes
it after k6 exits. It calls no mutation endpoint; RSCTF still performs its
normal deduplicated attachment-download audit write. `RSCTF_JWT_SECRET` is
required for local token minting.

Every knob is env-overridable: `TARGET`, `GAME`, `CID`, `VUS`, `RATE`, `UNKNOWN_RATE`,
`CONDITIONAL_RATE`, `DURATION`, `N`, `RSCTF_JWT_SECRET`, `PG_CONTAINER`,
`RSCTF_CONTAINER`, `NET`, `AD_NET`,
`LOAD_FIXTURE_ROOT`. The standalone player scenario also accepts
`THINK_MIN_SECONDS` / `THINK_MAX_SECONDS` (defaults 3–5 seconds) and sends each
real player session on its public-board polls. This keeps a normal reverse proxy's
anti-spoofing of forwarding headers from turning a logged-in player load into one
anonymous source-IP bucket. Lifecycle provisioning also accepts a paired immutable
`KOTH_CONTAINER_IMAGE` and `KOTH_CONTAINER_PORT`, allowing the default functional
hill fixture to be replaced independently of the Jeopardy `CONTAINER_IMAGE`.
`KOTH_CLAIM_SOURCE=api` selects the signed external-referee arena before the official
snapshot; the default is `marker`. Long distributed runs also use `FLEET`,
`DISTRIBUTED_TEAM_CLIENTS`, `LIFECYCLE_ISOLATED_SERVICES`, `TEAM_THINK_SECONDS`,
`TEAM_START_DELAY_SECONDS`, `EVENT_END_GRACE_SECONDS`, `TEAM_EVIDENCE_DIR`, and
`TEAM_CLIENT_CPUS`/`TEAM_CLIENT_MEMORY`. Competitive runs add
`REALISTIC_COMPETITION`, `SIMULATION_SEED`, `INTEGRATED_CHEAT_SIMULATION`,
`CHEAT_AT_FRACTION`, `RETAIN_EVENT`, and `LIFECYCLE_STATE_TAG`. Set
`RSCTF_BYOC_AGENT_IMAGE` to test a specific local RSCTF agent tag or immutable digest;
otherwise the harness reads the immutable companion digest embedded in the selected
running server image. A remote-only harness with no locally inspectable server container
must set the image explicitly; there is no release-specific fallback that can go stale.
Standalone BYOC fleet runs also accept `RSCTF_BYOC_SERVICE_IMAGE` and
`RSCTF_BYOC_RUN_ID`. The run id is a lowercase DNS-safe identifier and namespaces every
relay/service container. Cleanup selects the exact run ownership labels and refuses a
name/label mismatch; it never wildcard-removes every container matching `load_agent_*`.

### Exhaustive admin lifecycle (`npm run admin-lifecycle`)

This is the destructive privileged-admin acceptance gate. Its catalog is checked against
the registered routers and covers all **99 HTTP method/path operations** under
`/api/admin`, `/api/ad/admin`, `/api/admin/workers`, and the one-time
`/api/workers/enroll` surface, plus both admin
SignalR surfaces (`POST /hub/admin/negotiate` and the authenticated `/hub/admin`
WebSocket connection). It does not claim complete `/api/edit` organizer-plane coverage;
the whole-platform lifecycle exercises that separate, broader surface. It validates the
positive response contract for every catalogued operation, then proves that all 97
administrator-only HTTP operations reject a missing token, an ordinary User, and a
Monitor. Participation review separately proves same-game manager success plus unrelated
and cross-game manager rejection; enrollment separately proves invalid and replayed
tokens return 401. SignalR negotiate and WebSocket upgrade reject missing, User, and
Monitor credentials before an Admin handshake succeeds.

Before timing begins, k6 executes the finite 77-pair read matrix exactly once: 25 web
reads against the public origin and both direct web replicas (75 pairs), plus the worker
inventory read against the public and direct control origins (2 pairs). Its sample-count
threshold makes an omitted operation/origin pair fail the run. The later fixed-rate phase
rotates the same catalogued reads while `/livez` and `/healthz` are probed on every origin.

The lifecycle creates and removes users, a team, an event, challenges, submissions,
writeups, a live container, A&D state, anti-cheat evidence, build records, repository
bindings, owned Docker images, and a worker identity. Its image gate imports two trusted
`FROM scratch` challenge archives into an unstarted disposable game and lets the normal
builder publish their tags, reserved labels, immutable identities, and ownership rows.
It proves that `force=true` deletion and global pruning cannot remove referenced images,
deletes both challenge definitions through `/api/edit`, then exactly deletes one orphan
and prunes the other. No Docker tag/commit or ownership-ledger seeding is used. It also
imports a separate runnable archive, removes its published daemon-local image exactly as
an external host prune would, and starts the challenge as a real Accepted player. The
start must create one successful `RuntimeRepair` build record, republish an inspectable
immutable image, and launch a real container before exact cleanup. It also
mutates global branding and configuration before restoring them. Build retry/delete/prune
and repository scan paths really run. The repository fixture links a solved challenge to
its stable manifest identity, performs two real HTTP scans of the same retryable commit,
and requires its challenge ID, submission, first-solve row, counters, flag, and scoreboard
cell to remain equivalent. The worker enrollment token is really consumed and replay-rejected.
Cleanup is attempted after success or failure. Two delayed, exact zero-resource snapshots
must agree across fixture UUID/ID ledgers, Redis credential keys, blob metadata and local
bytes, repository checkouts, build/evidence rows, worker state, and container identities.
Each snapshot is preceded by `ADMIN_CLEANUP_STABILITY_MS` (default 2,000 ms).
The audit manifest stores before/after identity snapshots for every declared server role:
immutable container ID, Docker `StartedAt`, restart count, configured image, image ID, and
the live `/usr/local/bin/rsctf` SHA-256. Completion fails if any field changes. The ending
fatal-log audit addresses the original container IDs rather than replaceable Compose names,
with unchanged-identity checks on both sides of that log read.
This must never target production or a retained event.

Run it only against a dedicated Compose project with its own PostgreSQL and Redis data,
at least two web replicas, one singleton control replica, and a Docker backend allowed to
create the disposable fixture container. `TARGET` is the public/proxy origin;
`WEB_TARGETS` is a comma-separated list or JSON array of at least two distinct direct
web-replica origins; `CONTROL_TARGET` is the distinct direct control origin. All four
origins must reach the same isolated installation. The runner fails closed unless all of
the following acknowledgements are exact:

```sh
cd tests/load
export TARGET=http://127.0.0.1:58080
web1_ip=$(docker inspect --format '{{range .NetworkSettings.Networks}}{{println .IPAddress}}{{end}}' \
  rsctf-admin-rsctf-1 | awk 'NF { print; exit }')
web2_ip=$(docker inspect --format '{{range .NetworkSettings.Networks}}{{println .IPAddress}}{{end}}' \
  rsctf-admin-rsctf-2 | awk 'NF { print; exit }')
control_ip=$(docker inspect --format '{{range .NetworkSettings.Networks}}{{println .IPAddress}}{{end}}' \
  rsctf-admin-rsctf-control-1 | awk 'NF { print; exit }')
export WEB_TARGETS="http://$web1_ip:8080,http://$web2_ip:8080"
export CONTROL_TARGET="http://$control_ip:8080"
export ADMIN_LIFECYCLE_DISPOSABLE=1
export ADMIN_LIFECYCLE_STACK_MARKER=admin-stack-test-20260720
export CONFIRM_ADMIN_TARGET="$TARGET"
export CONFIRM_ADMIN_WEB_TARGETS="$WEB_TARGETS"
export CONFIRM_ADMIN_CONTROL_TARGET="$CONTROL_TARGET"

export RSCTF_JWT_SECRET='the isolated stack JWT secret'
export PG_CONTAINER=rsctf-admin-db-1
export REDIS_CONTAINER=rsctf-admin-redis-1
export PG_USER=rsctf
export PG_DATABASE=rsctf
export RSCTF_CONTAINER=rsctf-admin-rsctf-1
export ADMIN_RSCTF_CONTAINERS=rsctf-admin-rsctf-2,rsctf-admin-rsctf-control-1
export ADMIN_REPOSITORY_URL=https://github.com/dimasma0305/rsctf-challenges.git
export ADMIN_REPOSITORY_REF=main
export ADMIN_REPOSITORY_EXPECTED_COMMIT="$(
  git ls-remote "$ADMIN_REPOSITORY_URL" "refs/heads/$ADMIN_REPOSITORY_REF" |
    awk 'NR == 1 { print $1 }'
)"

SUMMARY_JSON=/tmp/rsctf-admin-k6.json \
  RATE=1 VUS=4 DURATION=30s KEEP_ADMIN_MANIFEST=1 \
  RSCTF_ACCEPTANCE_REPORTABLE=1 npm run admin-lifecycle
```

The dedicated Compose override must inject
`RSCTF_ADMIN_LIFECYCLE_MARKER=${ADMIN_LIFECYCLE_STACK_MARKER}` into every `rsctf`,
`rsctf-control`, `db`, and `redis` container (and configure each server with
`RSCTF_STORAGE_BACKEND=local`). The runner inspects these values itself: PostgreSQL and
Redis must carry the same exact marker and Compose project labels as the declared server
containers before the first database lock or SQL statement can run. An exported runner
variable alone is insufficient.

A bearer token is sent to the public origin, every direct web origin, and the direct
control origin. The runner and standalone k6 phase therefore require all three
`CONFIRM_ADMIN_*` values above and compare canonical origins in order before sending any
credential. Direct origins additionally bind one-to-one to the inspected server containers:
each must use plain HTTP, one of that container's Docker network IPs, and port 8080; web
origins must map to every declared `rsctf` replica and the control origin to the sole
`rsctf-control` replica. A non-loopback disposable target requires the additional exact acknowledgement
`ALLOW_REMOTE_ADMIN_LIFECYCLE="$TARGET"`. That variable only prevents an accidental
remote run; it does not make a shared or production installation safe. Every declared
server must be a Compose service carrying the exact `RSCTF_ADMIN_LIFECYCLE_MARKER`, use
the local disposable blob backend, and share one Compose project with the declared
PostgreSQL and Redis services. A PostgreSQL session advisory lock excludes lifecycle
runs started from other hosts in addition to the host-local process lock. `RATE=2` is the
enforced comparison ceiling for the fresh polling administrator; the runner rejects any
higher rate and fails on the first 429 or dropped iteration. Keep the `RATE=1` example for
lighter diagnostics. The 74-request setup matrix consumes the same 150-request/minute
account quota, so a quota-policy change is intentionally fail-closed. Optional
fixed-rate gates are `HEALTH_RATE`, `MAX_VUS`, `MAX_ADMIN_P95_MS`, and
`MAX_HEALTH_P95_MS`. `ADMIN_CONTAINER_IMAGE` selects the local/pullable source image
(default `nginx:alpine`).

Every declared web/control container must expose the same Docker `.Image` id and the
same live `sha256sum /usr/local/bin/rsctf`. Both identities and the configured image
reference for each container are stored in the manifest. This rejects a stale rolling
update and a bind-mounted debug binary even when its image metadata still matches.

Three external integrations must be ready before the run:

- Repository scan needs outbound HTTPS from the server to a read-only fixture containing
  one `.gzevent` and `challenges/Jeopardy/Misc/static-handout/challenge.yaml`.
  `ADMIN_REPOSITORY_URL` defaults to
  `https://github.com/dimasma0305/rsctf-challenges.git`; set `ADMIN_REPOSITORY_REF`
  to override its `main` ref. Reportable runs must set the full 40-character
  `ADMIN_REPOSITORY_EXPECTED_COMMIT`; `RSCTF_ACCEPTANCE_REPORTABLE=1` rejects an omitted
  value. The runner fails if the fetched commit differs and
  records the observed SHA in its manifest. The repository grading deliberately differs
  from the solved fixture, so each scan must report one protected grading update while
  retaining the historical evidence.
- Positive worker enrollment needs the control process to load a disposable issuer via
  `RSCTF_WORKER_CA_CERT`, `RSCTF_WORKER_CA_KEY`, and
  `RSCTF_WORKER_PUBLIC_ENDPOINT`. A full mTLS worker listener additionally uses the
  server certificate/key and listen settings documented in
  [`../../docs/deploy/workers.md`](../../docs/deploy/workers.md).
- With no mail sender, the default assertion requires credential delivery to report a
  truthful per-recipient failure. To exercise successful delivery, point the isolated
  stack at a capture-only SMTP sink and set `ADMIN_REQUIRE_SMTP=1`; do not use a real
  mailbox. This switch affects the credential-delivery branch only. The separate
  email-diagnostic route is intentionally negative-path coverage: it always supplies an
  invalid sender and must return a controlled 400 with no mail sent.

`openssl`, `zip`, `docker`, `psql` inside `PG_CONTAINER`, Node, and k6 are required. The runner
exports the complete k6 distribution to `SUMMARY_JSON` (or a unique
`/tmp/rsctf-admin-lifecycle-*-k6.json` by default), prints each one-shot route latency,
and stores pre/post container resource snapshots in its recovery/audit manifest.
Interrupted and failed runs retain `/tmp/rsctf-admin-lifecycle-*.json`; successful runs
remove it unless `KEEP_ADMIN_MANIFEST=1` is set. These manifests identify disposable
resources for recovery and must not be committed.

For a reportable performance comparison, retain the summary JSON and sample CPU/RAM
throughout the exact fixed-rate window. Pre/post point samples alone support functional
acceptance, not a CPU claim. Record the source/image identity, topology, rate, VUs,
duration, per-endpoint p50/p90/p95/p99/max, health and 5xx gates, aligned resource series,
cleanup/leak result, and fatal-log result in [`REPORT.md`](REPORT.md). Add an optimization
ledger row only when before and after use this same harness, fixture shape, and held rate.

### Exhaustive organizer lifecycle (`npm run edit-lifecycle`)

This destructive acceptance gate owns the separate `/api/edit` surface. Its catalog is
checked bidirectionally against production controller source and currently contains all
107 method/path operations (39 GET, 48 POST, 8 PUT, 1 PATCH, 11 DELETE). The runner creates one
future mutable event, one active managed A&D event, and one active KotH event. It then
validates every positive response contract and, for every route, proves missing-token
rejection plus the applicable role boundary. An administrator previews and applies a
scoring reset on the disposable future challenge, then verifies the decision and
restore point in its history. For both Super Admin bonus routes,
the runner checks manager and Admin denial against the disposable future game and
verifies that its bonus and revision stay unchanged. Real runtime
coverage includes challenge rebuild and test-container teardown, A&D provisioning,
filesystem drift/TAR export, service restart, checker override, service history,
SLA preview and audited exclusion, and KotH durable-cycle
recovery. The KotH fixture creates its referee key before the official snapshot, submits
one signed current-context arena snapshot, proves metadata never returns the key, then
revokes the credential without changing the frozen API source. A fixed-rate k6 phase polls
organizer reads before destructive operations.
Game creation is read back immediately and must preserve every supplied A&D/KotH timing
and policy knob. The KotH fixture is provisioned only through the public organizer
`EnsureContainers` route; acceptance follows its initial `KothTargets` → challenge →
`Containers` ownership chain and each replacement's `KothTargets` → active
`KothCrownCycles` chain, verifies the installation-scoped Docker labels and lack of a
published host port, and records that backend identity for exact cleanup. It never
creates or removes the host-global legacy `lckoth_hill` container. Game cloning also
checks template settings, challenge and static-flag equivalence, fresh key material, and
the absence of inherited live container or privileged A&D ownership. Game export/import
is read back through the public editor API and compared against its source for portable
game settings, challenge definitions, flags, and remote attachments; the imported poster
and deployment-local checker must be cleared while portable A&D policy remains intact.
The same run submits an archive whose duplicate division configuration fails after blob,
game, challenge, attachment, flag, and division writes have been attempted, then proves
that the transaction left zero matching database rows and no physical blob on any role.
The active A&D field also retains checker timing evidence in the manifest: every
successful service delivery must wait through its own configured grace period, at least two
services must have independently timed observations, and completion must remain
inside the configured jitter window plus the bounded checker execution allowance.
The manual-check override is exercised against a completed result inside a real
materialized epoch, and the replacement verdict is always different from the stored
one. The runner reads `AdCheckResults` back authoritatively and requires the exact
status, stamped note, and zeroed `sla_credit`; it also requires the affected
`AdEpochRollups` suffix to disappear. Four fixture-game scoreboard keys are populated
with run-specific Redis sentinels before the request and must all be absent afterward,
while the game's PostgreSQL `xmin` must advance as the stale-fill publication fence.
This proves authoritative evidence, durable-rollup, Redis L2, and revision-barrier
invalidation. It does not introspect another replica's process-local L1 directly;
cross-replica L1 convergence remains bounded by the tiered-cache TTL and its Rust unit
tests.

KotH recovery is no longer accepted merely because a cycle number exists. With its
scoring clock paused, the runner compare-and-swaps only the run-tagged active cycle and
its exact label-verified backend into durable `ReadinessPending`, stops that backend,
and calls the public manager recovery route. Acceptance requires the same cycle to
return to durable/visible `Active`, its reset attempt to advance, the stopped Docker
identity to be gone, a different fully owned runtime to be published through
`KothTargets`, and new-attempt receipts for `DestroyPending`, `CreatePending`,
`PublishPending`, `CapabilityPending`, `ReadinessPending`, and `FirewallPending`.
The direct phase fault is permitted only after the disposable-stack preflight and is
CAS-scoped by the random game/challenge titles, IDs, active phase, and exact runtime
identity; it is not a production-recovery procedure.

Use the same isolated Compose topology, marker, direct replica origins, confirmations,
JWT secret, PostgreSQL/Redis/container variables, and safety acknowledgements shown for
`admin-lifecycle` above. The two runners share both host and PostgreSQL advisory locks and
cannot overlap. The GitHub challenge-import route defaults to the public
`dimasma0305/rsctf-challenges` repository's
`challenges/Jeopardy/Misc/static-handout` example (the
main repository only stores that repository as a Git submodule); override it with
`EDIT_GITHUB_REPOSITORY`, `EDIT_GITHUB_REF`, and `EDIT_GITHUB_SUBPATH`. Runtime knobs are
`EDIT_CONTAINER_IMAGE`, `EDIT_AD_IMAGE`,
`EDIT_RATE`, `EDIT_VUS`, `EDIT_MAX_VUS`, `EDIT_DURATION`, and `EDIT_SUMMARY_JSON`.
Every run must set a full 40-character `EDIT_GITHUB_EXPECTED_COMMIT`. The runner resolves
the branch/tag with `git ls-remote` immediately before and after the HTTP import, requires
both observations to equal that commit, and records them. Do not pass the raw commit as
`EDIT_GITHUB_REF`: the current API clones with `git clone --branch`, so that field remains
a branch or tag. The two remote observations close ordinary branch-movement races but
cannot prove the server checkout against a move-away-and-back inside the request window;
the manifest records that residual TOCTOU limitation.

```sh
export EDIT_GITHUB_REPOSITORY=https://github.com/dimasma0305/rsctf-challenges.git
export EDIT_GITHUB_REF=main
export EDIT_GITHUB_SUBPATH=challenges/Jeopardy/Misc/static-handout
export EDIT_GITHUB_EXPECTED_COMMIT="$(
  git ls-remote "$EDIT_GITHUB_REPOSITORY" "refs/heads/$EDIT_GITHUB_REF" |
    awk 'NR == 1 { print $1 }'
)"
KEEP_EDIT_MANIFEST=1 EDIT_SUMMARY_JSON=/tmp/rsctf-edit-k6.json \
  RSCTF_ACCEPTANCE_REPORTABLE=1 npm run edit-lifecycle
```

`SKIP_EDIT_K6=1` skips only fixed-rate polling, not endpoint acceptance, and sets
`reportable:false`; `RSCTF_ACCEPTANCE_REPORTABLE=1` rejects the skip. Set
`KEEP_EDIT_MANIFEST=1` to retain the successful run's recovery/audit manifest alongside
`EDIT_SUMMARY_JSON`; failed runs always retain the manifest even when cleanup succeeds.
The manifest records scenario, cleanup, and orchestration-lease failures separately so
an aggregate failure cannot hide either the original endpoint error or recovery state.
The runner also requires the `zip` command to materialize disposable challenge
submission archives.
The default held rate is 4 requests/s for 20 seconds so the acceptance calls and
polling phase stay inside the per-account administrator/manager quotas; increase
it only with correspondingly isolated polling identities or adjusted test limits.
Cleanup finishes with two identical exact zero-residue snapshots, each preceded by
`EDIT_CLEANUP_STABILITY_MS` (default 2,000 ms), and completion rejects a panic/fatal log
record from any declared web/control container. Its manifest also retains exact before/after
server identities (container ID, start/restart evidence, configured/image IDs, and binary
hash); the final audit reads logs by the original IDs and rejects a replacement or restart.

The gate intentionally fails rather than claiming coverage when an endpoint is a stub.
In particular, an inspector create must return the persisted public `Containers.id`
UUID, that row must resolve to an owned Docker backend with no published host port, and
its paired delete must prove both identities are absent. Failed/interrupted runs retain
an exact `/tmp/rsctf-edit-lifecycle-*.json` recovery manifest; successful cleanup removes
it unless `KEEP_EDIT_MANIFEST=1` is set.

### Multi-domain isolation (`npm run multi-domain`)

This focused destructive gate closes the cardinality gap in the broad lifecycle: one
fresh event contains exactly two enabled A&D challenges, two independent service
endpoints, two accepted teams, and two enabled KotH hills. It requires the complete
2×2 A&D service/flag matrix and the complete 2×2 hill-capability matrix, with unique
flags and capabilities scoped through their service, target, and crown cycle. One real
batch submits a different team's flag from both A&D challenges and proves that the two
durable attacks retain their original challenge identity. Both of the caller's own flags
must return `self_attack` without inserting a row.

For KotH, the runner obtains the same team's two capabilities through different direct
web replicas, writes hill 1's capability into hill 2, and waits for a healthy, scorable
checker observation. Acceptance requires hill 2 to observe the marker but resolve no
token, controller, or responsible team. That observation is bound to the exact destination
cycle, container, reset attempt, A&D round, and planned cycle window. It then pauses
scoring, moves both exact active
cycles to `ReadinessPending`, and gives only the lower-ID hill a missing checker path.
The historical public recovery URL must return a controlled 4xx for that hill while
the higher-ID hill still returns to `Active`; after restoring the exact checker path,
the fixed `/api/stateful` URL must recover the lower hill to `Active`. The later hill's
readiness-failure counter may not change, and the server-log audit rejects any checker
or iptables ownership failure on every role. This is the live regression for both a
failed lower-ID hill starving later hills and a privileged recovery landing on a web
replica.

The runner has no k6 phase and makes no performance claim. It reuses the strict
`admin-lifecycle` target acknowledgements, three-role Compose/marker proof, host and
PostgreSQL locks, immutable server identity checks, and fatal-log audit. Every helper
container has run/game/challenge/role ownership labels. Cleanup removes only identities
whose labels still match, then requires two identical all-zero scoped database,
checker-path, image, and Docker snapshots. The database snapshot enumerates the run's
game, challenge, roster, A&D/KotH engine, rollup, build, event, notice, manager,
division, credential, container, and anti-cheat identities; its fixed schema rejects
missing or extra fields. Failed runs retain `/tmp/rsctf-multi-domain-<run>.json`; set
`KEEP_MULTI_DOMAIN_MANIFEST=1` to retain a successful audit manifest.

Use the same dedicated split-role stack described in the admin section. This is the
complete required environment and invocation; replace only the project-specific names,
origins, and secret:

```sh
cd tests/load
export TARGET=http://127.0.0.1:58080
export WEB_TARGETS=http://172.30.0.11:8080,http://172.30.0.12:8080
export CONTROL_TARGET=http://172.30.0.13:8080
export CONFIRM_ADMIN_TARGET="$TARGET"
export CONFIRM_ADMIN_WEB_TARGETS="$WEB_TARGETS"
export CONFIRM_ADMIN_CONTROL_TARGET="$CONTROL_TARGET"
export ADMIN_LIFECYCLE_DISPOSABLE=1
export ADMIN_LIFECYCLE_STACK_MARKER=replace-with-the-stack-marker
export RSCTF_JWT_SECRET='replace-with-the-isolated-stack-secret'
export PG_CONTAINER=rsctf-disposable-db-1
export REDIS_CONTAINER=rsctf-disposable-redis-1
export PG_USER=rsctf
export PG_DATABASE=rsctf
export RSCTF_CONTAINER=rsctf-disposable-rsctf-1
export ADMIN_RSCTF_CONTAINERS=rsctf-disposable-rsctf-2,rsctf-disposable-rsctf-control-1
export NET=rsctf-disposable_default
export AD_NET=rsctf-disposable-ad
KEEP_MULTI_DOMAIN_MANIFEST=1 npm run multi-domain
```

The marker must exist as `RSCTF_ADMIN_LIFECYCLE_MARKER` inside every declared server,
PostgreSQL, and Redis container; exporting it only in the runner is insufficient. The
direct origins must resolve one-to-one to the declared Docker containers. Optional
`KOTH_CONTAINER_IMAGE` plus `KOTH_CONTAINER_PORT` selects an already-attested immutable
hill fixture; both must be set together. Otherwise the runner builds the repository's
local competitive hill fixture. Other bounded knobs are
`MULTI_DOMAIN_OBSERVATION_TIMEOUT_SECONDS` (30–240, default 90),
`MULTI_DOMAIN_CLEANUP_STABILITY_MS` (1,000–10,000, default 2,000), and a unique
`MULTI_DOMAIN_RUN_ID` (lowercase DNS-safe, at most 32 characters).

### Privileged organizer hubs (`npm run organizer-hubs`)

This destructive gate exercises both privileged SignalR transports rather than only
their negotiate responses. A runtime covered-set must contain each of the six registered
method/path surfaces exactly once: AdminHub negotiate/upgrade, global containerExec
negotiate/upgrade, and game-scoped containerExec negotiate/upgrade. It proves
anonymous/User rejection and Admin acceptance, receives one real `ReceivedLog` event,
runs `Open`/`Input`/`Resize`/`Close` against an
exact installation-owned Docker container, rejects an arbitrary raw container id, and
proves live sockets close after an Admin role/security-stamp rotation. It also creates a
one-team disposable A&D event and exercises the BYOC `E` exec stream through the pinned
agent artifact. An ordinary user is then granted exact `GameManagers` membership and
uses `/hub/containerExec/games/{gameId}` for a real same-game BYOC shell. The scenario
requires both negotiate and WebSocket GET to reject missing credentials, an unassigned
ordinary user, a cross-game manager, and an Admin targeting a deletion-pending game. It
also proves a cross-game public container and arbitrary raw host id are rejected,
removes the membership while the shell is still active, observes its outbound
`Closed(..., "authorization revoked")`, proves a post-revocation `Input` has no side
effect, and requires renegotiation to return 403. Its fixed-rate phase covers repeated
platform-Admin and game-manager negotiate, WebSocket, and complete exec traffic. Exact
user, log, database, game, fleet, and Docker cleanup is checked in two delayed,
identical zero-residual snapshots.

`ORGANIZER_HUB_WEB_TARGETS` must contain at least two distinct direct web origins, with
one matching container per origin. Every origin is probed directly: global and scoped
containerExec negotiate routes must be absent, and their WebSocket upgrades must fail.
The plain GET check accepts only a true unmatched response or the web replica's HTML SPA
fallback. Conversely, the direct control origin must not expose AdminHub, `/api/admin`,
or `/api/edit`. The admin target must bind directly to a disposable `web` container.
The exec target must bind directly to the `control`/`network` container that owns the
writable Docker socket and is attached to both acknowledged tunnel networks. Repeat
every discovered value in its confirmation variable before any credential is sent:

```sh
cd tests/load
export TARGET=http://172.30.253.131:8080
export CONTROL_TARGET=http://172.30.253.130:8080
export ORGANIZER_HUB_ADMIN_TARGET="$TARGET"
export ORGANIZER_HUB_EXEC_TARGET="$CONTROL_TARGET"
export ORGANIZER_HUB_WEB_TARGETS="http://172.30.253.131:8080,http://172.30.253.132:8080"
export ORGANIZER_HUB_ADMIN_CONTAINER=rsctf-test-rsctf-1
export ORGANIZER_HUB_EXEC_CONTAINER=rsctf-test-rsctf-control-1
export ORGANIZER_HUB_WEB_CONTAINERS=rsctf-test-rsctf-1,rsctf-test-rsctf-2
export ORGANIZER_HUB_PG_CONTAINER=rsctf-test-db-1
export ORGANIZER_HUB_REDIS_CONTAINER=rsctf-test-redis-1
export PG_CONTAINER="$ORGANIZER_HUB_PG_CONTAINER"
export REDIS_CONTAINER="$ORGANIZER_HUB_REDIS_CONTAINER"
export RSCTF_CONTAINER="$ORGANIZER_HUB_EXEC_CONTAINER"
export NET=rsctf-test_default
export AD_NET=rsctf-test_ad-services
export RSCTF_JWT_SECRET='the isolated stack JWT secret'
export ADMIN_LIFECYCLE_STACK_MARKER=organizer-stack-test-20260720

export ORGANIZER_HUBS_DISPOSABLE=1
export CONFIRM_ORGANIZER_HUB_ADMIN_TARGET="$ORGANIZER_HUB_ADMIN_TARGET"
export CONFIRM_ORGANIZER_HUB_EXEC_TARGET="$ORGANIZER_HUB_EXEC_TARGET"
export CONFIRM_ORGANIZER_HUB_WEB_TARGETS="$ORGANIZER_HUB_WEB_TARGETS"
export CONFIRM_ORGANIZER_HUB_ADMIN_CONTAINER="$ORGANIZER_HUB_ADMIN_CONTAINER"
export CONFIRM_ORGANIZER_HUB_EXEC_CONTAINER="$ORGANIZER_HUB_EXEC_CONTAINER"
export CONFIRM_ORGANIZER_HUB_WEB_CONTAINERS="$ORGANIZER_HUB_WEB_CONTAINERS"
export CONFIRM_ORGANIZER_HUB_PG_CONTAINER="$ORGANIZER_HUB_PG_CONTAINER"
export CONFIRM_ORGANIZER_HUB_REDIS_CONTAINER="$ORGANIZER_HUB_REDIS_CONTAINER"
export CONFIRM_ORGANIZER_HUB_COMPOSE_PROJECT=rsctf-test
export CONFIRM_ORGANIZER_HUB_NETWORK="$NET"
export CONFIRM_ORGANIZER_HUB_AD_NETWORK="$AD_NET"

ORGANIZER_HUB_RATE=1 ORGANIZER_HUB_VUS=4 ORGANIZER_HUB_DURATION=20s \
  RSCTF_ACCEPTANCE_REPORTABLE=1 ORGANIZER_HUB_REQUIRE_BYOC=1 \
  KEEP_ORGANIZER_HUB_MANIFEST=1 \
  SUMMARY_JSON=/tmp/rsctf-organizer-hubs.json npm run organizer-hubs
```

The dedicated Compose override must inject
`RSCTF_ADMIN_LIFECYCLE_MARKER=${ADMIN_LIFECYCLE_STACK_MARKER}` into the declared web,
control, PostgreSQL, and Redis containers. The runner inspects the exact value and one
Compose project on every declared resource before it can issue SQL or mutate Docker;
exporting the runner variable without placing the marker inside each container is insufficient.

BYOC execution is required by default, so an unavailable pinned agent artifact fails the
scenario. `ORGANIZER_HUB_DIAGNOSTIC_SKIP_BYOC=1` is the only BYOC opt-out: it substitutes
an installation-owned local container only to diagnose scoped routing and marks the
evidence non-reportable. The legacy `SKIP_ORGANIZER_HUB_BYOC` and an ambiguous
`ORGANIZER_HUB_REQUIRE_BYOC=0` are rejected. `SKIP_ORGANIZER_HUB_LOAD=1` remains an
explicit developer-only fixed-rate-load skip and also sets `reportable:false`.
`RSCTF_ACCEPTANCE_REPORTABLE=1` rejects either diagnostic skip. The organizer gate now
shares the host process lock and PostgreSQL advisory lease used by admin/edit, records
before/after immutable container, start/restart, configured-image, image-ID, and live-binary
identity for every declared server, and rejects any drift or panic/fatal log record before
completion. Fatal logs are read from the original container IDs, with identity rechecked
immediately before and after the audit. Its two exact zero-residue snapshots are each
preceded by `ORGANIZER_HUB_CLEANUP_STABILITY_MS` (default 2,000 ms), and the delay is
stored in the manifest.

The runner writes a mode-0600 `/tmp/rsctf-organizer-hubs-*.json` recovery/audit
manifest without bearer tokens or security stamps. Failures retain it even after a
successful cleanup. Successful runs remove it unless
`KEEP_ORGANIZER_HUB_MANIFEST=1` is set; retain it with `SUMMARY_JSON` for release
evidence. Scenario, cleanup, and lease-release failures are stored separately so a
cleanup problem never overwrites the organizer operation that failed first.

### Redis outage (`npm run redis-outage`)

This fixed-rate micro-harness stops one explicitly acknowledged Compose Redis service,
waits for `/livez` to remain 200 while `/healthz` reports the dependency outage, sends
malformed registration requests that must remain HTTP 400 responses with p95 latency
below 1,000 ms, and restores Redis in a `finally` block. It then waits for `/healthz`
to recover without restarting rsctf. Use only a disposable stack; the exact container
name must be repeated as the acknowledgement:

```sh
cd tests/load
TARGET=http://127.0.0.1:58080 \
REDIS_CONTAINER=rsctf-test-redis-1 \
CONFIRM_REDIS_OUTAGE=rsctf-test-redis-1 \
RATE=1 DURATION=15s SUMMARY_JSON=/tmp/rsctf-redis-outage.json \
npm run redis-outage
```

Non-loopback targets require a second exact acknowledgement through
`CONFIRM_REMOTE_REDIS_OUTAGE=<target origin>`. The scenario fails on a dropped
iteration, a response other than 400, p95 latency at or above 1,000 ms, or an
unsuccessful dependency recovery.

### A&D submit batch (`npm run ad-submit-batch`)

This narrow micro-harness measures the A&D flag lookup, eligibility, deduplication, and
result-encoding paths with `ad_submit_ms` at a held arrival rate. Every request contains
the endpoint's maximum 100-entry batch. `BATCH_SHAPE=repeated` repeats one supplied
current flag; a correctly scoped attacker accepts it at most once and every remaining
result must be `duplicate`. `BATCH_SHAPE=distinct-known` requires `FLAGS_JSON` with
exactly 100 distinct engine-shaped flags that the attacker already captured and expects
100 `duplicate` results. `BATCH_SHAPE=distinct` generates 100 deterministic,
valid-shaped but deliberately unknown flags and expects 100 `wrong` results. Per-status
counters are exported as `ad_submit_status_*`; any unexpected result, 429, or 5xx fails
the run.

It never queries PostgreSQL, discovers a flag, or mints a credential. Use only a
disposable live game, explicitly supply an Accepted attacker's bearer token and another
team's current active flag, and acknowledge that a known, uncaptured flag can change
scoring:

```sh
cd tests/load
read -rsp 'Attacker bearer token: ' TOKEN; export TOKEN; printf '\n'
read -rsp 'Current opponent flag: ' FLAG; export FLAG; printf '\n'
CONFIRM_MUTATING_LOAD=1 GAME=42 RATE=1 VUS=4 DURATION=30s \
  SUMMARY_JSON=/tmp/rsctf-ad-submit-batch.json npm run ad-submit-batch
unset TOKEN FLAG
```

For the two controlled variants, add `BATCH_SHAPE=distinct`, or read the known
fixture flags without putting them in shell history:

```sh
read -rsp 'Attacker bearer token: ' TOKEN; export TOKEN; printf '\n'
read -rsp 'JSON array of 100 known flags: ' FLAGS_JSON; export FLAGS_JSON; printf '\n'
FLAG="$(node -e 'process.stdout.write(JSON.parse(process.env.FLAGS_JSON)[0])')"; export FLAG
CONFIRM_MUTATING_LOAD=1 GAME=42 RATE=1 VUS=4 DURATION=30s \
  BATCH_SHAPE=distinct-known npm run ad-submit-batch
unset TOKEN FLAG FLAGS_JSON
```

The known array must contain exactly 100 unique values and is intended for a
pre-seeded disposable fixture; do not put live flags or bearer tokens in
repository files or command history.

The defaults hold one batch request per second for 30 seconds; `RATE` is bounded to 20
and duration to 10 minutes to prevent an accidental flood. For a before/after claim,
use the same disposable fixture, rate, VUs, duration, current flag window, and resource
sampler for both release builds. Do not compare runs that cross a round-expiry boundary.
Repeated batches cost one rate-limit token because they contain one distinct plausible
flag. Each `distinct` or `distinct-known` request costs 100. A 30-second distinct campaign
therefore requires starting that isolated rsctf process with
`RSCTF_AD_SUBMIT_BURST_FLAGS=3200`; never copy that benchmark override to production.

### Trusted worker plane (`npm run worker`)

This gate targets the outbound mTLS worker plane, not the player-facing BYOC relay.
Start rsctf with `RSCTF_CONTAINER_BACKEND=worker`, complete one-time enrollment, and
leave one or more native Linux agents online. The selected Jeopardy challenge
must be enabled, use a per-team container, and reference immutable images that the
selected workers can run. Its exposed service should answer the configured TCP probe;
the default probe is a minimal HTTP/1.1 request.

```sh
GAME=42 CID=317 FLEET=10 RATE=20 VUS=20 DURATION=30s npm run worker

# Optional, safe server-side disconnect/reconnect drill before workloads are placed.
# It refuses a worker with active workloads unless explicitly overridden.
WORKER_IDS=018f3c6a-d79b-7cc0-8f68-8fdbad0f57bb \
RECONNECT_WORKER=1 FLEET=2 npm run worker
```

The Node orchestrator uses distinct Accepted participations to create real Jeopardy
containers concurrently, verifies their exact assignment/generation rows reach
`Present/Ready`, and hands their authenticated `/api/proxy/{id}` entries to k6. k6
opens fresh WebSocket/TCP streams at a constant arrival rate while polling the admin
worker list, `/livez`, and `/healthz`. The orchestrator then destroys every container,
requires `Absent/Absent`, and checks that worker leases stayed current and session
epochs never moved backwards. Cleanup runs after failures too. No enrollment secret,
client certificate, or worker private key enters k6.

Worker-specific knobs are all environment-overridable: `FLEET` (or `N`), `CYCLES`,
`MIN_WORKERS`, `WORKER_IDS`, `WORKER_OS`, `RATE`, `VUS`, `MAX_VUS`,
`HEALTH_POLL_RATE` (or the legacy `WORKER_POLL_RATE`),
`WORKER_INVENTORY_INTERVAL_SECONDS`, `DURATION`, `STREAM_TIMEOUT_MS`, `PROBE_PAYLOAD`,
`EXPECT_PROXY_RESPONSE`, `EXPECTED_RESPONSE_MARKER`, `MAX_PROXY_FAILURE_RATE`,
`MAX_PROXY_RESPONSE_MISSING_RATE`, `MAX_PROXY_RESPONSE_INVALID_RATE`,
`MAX_PROXY_STREAM_FAILURE_RATE`,
`MAX_PROXY_RATE_PER_IDENTITY`, `DEBUG_PROXY_ERRORS`,
`OPERATION_COOLDOWN_MS`, `ABSENT_TIMEOUT_MS`,
`API_TIMEOUT_MS`, `PROXY_READINESS_DELAY_MS`, `RECONNECT_WORKER`, `RECONNECT_WORKER_ID`,
`RECONNECT_TIMEOUT_MS`, `ALLOW_ACTIVE_RECONNECT`, `ALLOW_SESSION_CHANGES`,
`EXPECTED_SERVICE_COUNT`, `EXPECTED_REPLICA_COUNT`, and `SAMPLE_RESOURCES`.
`ROLLOUT_UP_SPEC_JSON` plus `ROLLOUT_DOWN_SPEC_JSON` opt into a deliberate live
definition rollout; both require the direct database audit. The gate runs the same
fixed-rate proxy/health phase before scale-up, after scale-up, and after scale-down.
Worker `Ready` means every declared TCP port on every replica accepted a connection, so
the gate opens proxy streams immediately by default. `PROXY_READINESS_DELAY_MS` can add
an optional 0–60 second post-Ready diagnostic delay; it defaults to zero and is not
needed for listener startup correctness.
Platform liveness/readiness remains sampled once per second by default, while the
authenticated worker inventory is sampled once per 10 seconds (configurable from
10–300 seconds). This stays within the inventory endpoint's sustained query budget;
any HTTP 429 is retained separately as `worker_list_429` and fails the phase. Proxy
upgrade failures remain `proxy_handshake_failure`; errors after a successful upgrade
are reported independently as `proxy_stream_failure`.
Missing-response, invalid-marker, and stream-failure measurements begin only after an
HTTP 101 upgrade. Marker validation accepts text or binary WebSocket frames and a
marker split across frames; the isolated fixture defaults to
`Shared rsctf demo service`.
Every proxy endpoint must use a distinct player identity. The orchestrator fails before
provisioning unless fixed `RATE / FLEET` is at most 2 requests/s per identity, leaving
headroom below the platform's authenticated 150-request/60-second limit across repeated
base, scaled, and restored phases. Increase `FLEET` or reduce `RATE`; use
`MAX_PROXY_RATE_PER_IDENTITY` only when the tested deployment deliberately has a
different authenticated limit. HTTP 429 upgrades are counted separately as
`proxy_upgrade_429` and fail the phase.
Set `PLAYER_TOKENS` / `ADMIN_TOKEN` to explicit JWTs when desired.
`SKIP_DB_AUDIT=1` supports a remotely hosted API when direct PostgreSQL inspection is
unavailable, at the cost of skipping durable desired/observed-state assertions.
`WORKER_IDS` scopes the gate and fails if the scheduler places a workload elsewhere;
it does not change scheduler policy. Pin the challenge to a worker-local image or drain
other compatible workers when an exact-host run is required.

**Current trusted-worker baseline** (18 July 2026): one native Linux Docker agent,
12 workload slots, `FLEET=12 CYCLES=2 RATE=20 VUS=20 DURATION=20s`, and a two-service
workload scaled from 3 → 5 → 3 replicas. All 2,405 proxy streams returned the expected
application marker with zero handshake, stream, response, 429, 5xx, health, or inventory
failures. Across the six fixed-rate phases, proxy p50 was 49–51 ms and p95 was 52–59 ms.
The 29 warning-free resource samples completed inside those six load windows measured
21.80% total CPU on average (35.60% nearest-rank p95, 38.78% max) and 890.23 MiB peak
total RAM. This is a first held-rate resource baseline, not a before/after CPU result.
The same-shape readiness diagnostic improved valid delivery from 137/201 (68.159%) to
201/201 (100%); its old latency distribution was failure-censored, so this is a
correctness result rather than a CPU or latency optimization claim. See exact image and
binary hashes, every phase percentile, lifecycle convergence, the held-load table, the
complete 77-sample CPU/RAM series, and limitations in
[`REPORT.md`](REPORT.md#trusted-worker-functional-readiness-and-replica-campaign--18-july-2026).

Set `SUMMARY_JSON=/absolute/path.json` to retain the complete k6 metric distribution.
With `CYCLES>1`, the orchestrator inserts `.cycle-N` before the extension so one cycle
cannot overwrite another. A rollout run additionally inserts `.base`, `.scaled`, or
`.restored` for its three fixed-rate phases. For the remote `worker-plane.mjs` runner,
`SAMPLE_RESOURCES` is intentionally only a pre/post point sample. A performance claim
still requires a CPU/RAM time series or bracketed cumulative cgroup CPU at the same
fixed rate, and an optimization-ledger row requires before and after runs from the same
harness and workload shape. The isolated `worker-local` runner instead writes a
one-second series when `RESOURCE_JSON` is set.

#### Native worker restart

Use the [isolated Linux setup](#isolated-current-tree-linux-acceptance-npm-run-worker-local)
below on a **disposable Linux host**. Export the same two source fingerprints.
Use the default local Docker socket with no existing worker owner, no other
workloads and no project name override. Reserve a fresh evidence filename.

```sh
WORKER_RESTART_DISPOSABLE=1 SUMMARY_JSON=/tmp/rsctf-native-restart.json npm run worker-restart
```

The fixture creates its own database, loopback listeners, CA, worker identity
and random Compose project. It uses the all-in-one role so a single process
loss interrupts the executor and the mTLS listener together. Both isolated
worker runs check enrolment in the administrator API before the first agent
connection, then check the first Linux and Docker report. The normal
`worker-local` run still measures fixed-rate proxy traffic.

The restart case launches a three-replica instance and saves a five-replica
definition. It pauses its own agent child until the executor publishes the new
generation, sends SIGTERM to the verified application container and checks
readiness withdrawal. It kills that process during drain, resumes the agent
and starts the same application container. The fixture never writes a worker
observation or changes a lease. Budget at least 20 minutes after image builds.

The evidence separates server readiness, a new authenticated session,
generation convergence and job completion from the time of process death.
The original 900-second job lease must expire before reclaim. Allow 30 seconds
from expiry to receipt. One bounded PostgreSQL counter row checks for early
claims, stale writes, repeated generation advances and duplicate receipts.
Docker event windows and ownership labels must account for exactly eight
creates across the two generations. Missing event history invalidates the run.
Replaying the operation must return the same receipt and replicas. Teardown
must reach the next absent generation with no remaining containers. Keep
split-role network failover and external-client results separate.

#### Isolated current-tree Linux acceptance (`npm run worker-local`)

The local wrapper is the reproducible smoke/E2E path when no worker fleet is already
available. It builds the current Dockerfile and `worker-agent` release binary, generates
a seven-day throwaway worker PKI, and starts a uniquely named Compose project on two
random loopback ports. It then bootstraps an admin, enrolls one native agent through
`--token-stdin`, builds a worker-local HTTP fixture, provisions a real Jeopardy game and
Accepted teams, and invokes the same fixed-rate `worker-plane.mjs` gate. The challenge
is an aggregate two-service workload: two stateless primary replicas plus one sidecar
replica. Each cycle verifies the initial 2-service/3-replica topology, deliberately
rolls the live fleet up to five replicas (three primary plus two sidecars), verifies
Ready state and proxy traffic, then rolls back to three and proves the surplus Docker
replicas disappeared. Rollout convergence is measured separately from create/destroy.
The wrapper and gate both assert that the saved definition finishes at the base shape.
The wrapper reads the administrator inventory before enrollment, after certificate
issuance with the agent stopped and after the first online platform report.
It requires the same worker throughout and the same certificate at first report.
The optional resource artifact stores these checks in `artifacts.workerInventory`.
The restart summary stores them in `workerInventory`. The loopback fixture
leaves the [LAN and NetBird rehearsal](../../docs/deploy/workers.md#verify-enrollment-on-lan-and-netbird)
to the event operator.
It passes the agent's host-network-boundary acknowledgement and unbounded-storage
development override only for this known local fixture; this acceptance run is not an
adversarial container-isolation or writable-layer quota test.

```sh
cd tests/load
export E2E_EXPECTED_TRACKED_SHA256="$(
  cd ../.. &&
  ! git submodule status --recursive | grep -q '^[+-U]' &&
  git submodule foreach --quiet --recursive \
    'git diff HEAD --quiet -- && test -z "$(git ls-files --others --exclude-standard)"' &&
  {
    printf 'HEAD\n'
    git rev-parse --verify HEAD
    printf 'DIFF_HEAD_BINARY\n'
    git diff HEAD --binary
    printf 'SUBMODULE_STATUS\n'
    git submodule status --recursive
  } | sha256sum | cut -d' ' -f1
)"
export E2E_EXPECTED_UNTRACKED_SHA256="$(cd ../.. && git ls-files --others --exclude-standard -z | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)"
SUMMARY_JSON=/tmp/rsctf-worker-e2e.json \
RESOURCE_JSON=/tmp/rsctf-worker-e2e-resources.json \
FLEET=5 RATE=10 VUS=10 DURATION=10s \
npm run worker-local
```

Both source fingerprints are mandatory. The wrapper verifies them before the
build, after the Docker build has consumed its context, and immediately before
resource sampling and k6 start. Any drift fails closed without accepting a
mixed-revision result. The tracked value covers the exact `HEAD`, staged and
unstaged changes relative to it, and recursive submodule commit/status output;
fingerprinting refuses a missing, mismatched, dirty, or untracked submodule.
The untracked value is the SHA-256 of the sorted `sha256sum` manifest, matching
the command above.

This requires `cargo`, `openssl`, `docker compose`, Node, k6, and an initialized
fixture submodule (`git submodule update --init --recursive examples/challenge-repository`).
The default project is
`rsctf-worker-e2e-<pid>-<random>`; its containers, network, volumes, PKI, agent state, exact
worker-labelled workloads, and temporary image tags are removed on success or failure.
It rejects the reserved `rsctf` name and any project/image collision before building,
and never runs `compose down`, SQL, or Docker cleanup without an in-process ownership
claim. Set `E2E_PROJECT` to another fresh lowercase name when desired. `E2E_HTTP_PORT` and
`E2E_WORKER_PORT` pin otherwise-random loopback ports. Repeated runs may reuse explicit
artifacts with `E2E_RSCTF_IMAGE`, `E2E_AGENT_BIN`, and `E2E_FIXTURE_IMAGE`; using those
overrides means the runner no longer proves that artifact came from the current tree.
`E2E_KEEP_IMAGES=1` retains only image tags built by the wrapper for inspection.
The Compose environment is allowlisted, ignores deployment `.env` files, pins local
storage and the all-in-one role, and defaults to the Docker `default` context; use
`E2E_DOCKER_CONTEXT`, `E2E_POSTGRES_IMAGE`, or `E2E_REDIS_IMAGE` only as deliberate test
overrides. The resource artifact records and verifies the actual running rsctf,
PostgreSQL, and Redis image IDs plus the running agent executable hash.

Direct database audits accept `PG_CONTAINER`, `PG_USER`, and `PG_DATABASE`; their
defaults remain compatible with the historical load stack. The isolated wrapper sets
all three explicitly for its private PostgreSQL container.

For a reportable fixed-rate local run, `RESOURCE_JSON` records a timestamped series
for the isolated rsctf/PostgreSQL/Redis containers, every worker-owned replica
container present at each sample, and the native agent process. The default interval
is 1 second; override it with `RESOURCE_INTERVAL_MS`. Pair this artifact with
`SUMMARY_JSON`, and retain the gate's Ready/Absent plus lease/session integrity result.
Every required rsctf/PostgreSQL/Redis/agent sample must contain complete CPU/RAM data;
otherwise the artifact is marked `invalid-metrics` and the runner exits nonzero.

For cleanup safety, `TEAM_EVIDENCE_DIR` must be
`/tmp/rsctf-team-event-evidence` or a suffixed sibling. WireGuard/JWT client material
lives in the run-scoped
`/tmp/rsctf-load-vpn-clients-g<game>-<run>` directory. Every client is labeled with
the exact owner, game, run, participation, and cohort index; creation records the full
container identities, and start, status, recovery, and teardown validate that ownership
before acting. Cleanup never sweeps a global team-client label or name prefix. A final
cohort-wide `/Ad/Targets` probe also verifies each automation token immediately before
container creation and rotates only a rejected credential, preventing an intervening
rotation from leaving one player on `401` responses for the event.

Lifecycle state can be isolated with `LIFECYCLE_STATE_TAG` (1–32 lowercase letters,
digits, or hyphens). The default manifest is `.lifecycle-state.json`; a tag such as
`competitive-100` selects `.lifecycle-state-competitive-100.json`. Use the same tag for
provision, lifecycle, and teardown. Manifests are written atomically with mode `0600`.
Unless `TEAM_EVIDENCE_DIR` is explicit, the same tag also selects
`/tmp/rsctf-team-event-evidence-<tag>`, so a later tagged run cannot erase a retained
event's per-team evidence.
Teardown scans every lifecycle manifest before deleting games, so a game retained by
any manifest is protected unless `DELETE_RETAINED_EVENT=1` is explicit. `RETAIN_EVENT=1`
also requires `KEEP=1`. Tags isolate saved state; BYOC relay names are still shared, so
provision and lifecycle hold one host-local exclusive lease. Distributed player names
and configuration directories are run-scoped. Every relay,
service, and flag volume also carries immutable game/challenge/participation ownership
labels; adoption and teardown require that exact identity and never sweep a name prefix.
A second
orchestrator fails before it can mutate state; the lifecycle's own provision child
inherits the same lease. A Linux abstract Unix socket is the authority, so the kernel
releases a dead owner's lease without stale-PID cleanup or a successor race; the owner
file remains mode `0600` diagnostic metadata only.

The sanitized findings and five-minute resource series from the one-hour, 100-team
distributed event are in [`REPORT.md`](REPORT.md).

## Baselines & findings (single-node, docker)

**Production scoring acceptance** (2 August 2026) compared the same 20-team
Jeopardy plus 20-team A&D/Leaderboard fixture for five minutes at 400 VUs and
four BYOC tunnels before and after A&D publication was decoupled from the
independent KotH crown transition. Publication p95 improved from 9.638 to 5.662
seconds (-41.3%), maximum lag improved from 10.453 to 5.703 seconds (-45.4%),
and unpublished/late rounds changed from one to zero. The after run served
1,189,584 requests at 3,840.847 req/s, passed 1,190,232 semantic checks, and had
zero server 5xx, unexpected non-2xx, readiness, liveness, scoring-integrity,
anti-cheat, or panic failures. It dropped 34 of 337,785 scheduled iterations
(0.0101%); this and the mixed endpoint p95 movements are retained in the full
report rather than omitted. Exact distributions, resource samples, immutable
release digests, and teardown evidence are in
[`REPORT.md`](REPORT.md#production-full-event-acceptance-and-ad-publication-runway--2-august-2026).

**Sustained-event operational hardening** (25 July 2026) corrected the live
30-second A&D/KotH cadence from approximately 35 seconds to exactly 30 seconds,
bounded persistent delivery/checker incident logs, shortened burst-connection
retention, bounded every core/load-container Docker log, and made interrupted
load-fixture cleanup release its exact blob owners safely. The new read-only
`npm run polled-read` gate held 300 requests/s for 60 seconds across the five
dominant polling endpoints: 18,001/18,001 HTTP 200 responses, zero 429/5xx/auth
failures/drops, overall p95 8.240 → 6.817 ms, and p99 21.110 → 12.256 ms.
The after 100-team fixture returned roughly twice the bytes, and a concurrent
fixture provision polluted the CPU series, so this is a production
no-regression result rather than a causal optimization-ledger row. A follow-up
acceptance also replaced the stale July 19 BYOC harness pin: load fixtures now
consume the immutable companion-agent digest advertised by the selected server
image and reject a mutable companion label. A clean replicated 10-team,
five-minute acceptance then completed 5,599 HTTPS/VPN requests, 110 accepted A&D
captures, 50 KotH captures, and 495/495 health/readiness probes with every
integrity gate clean. The harness now routes and verifies WireGuard through the
singleton control owner and will not resume scoring until all expected
handshakes are current. Exact
artifacts, endpoint distributions, resource samples, cadence evidence, release
checks, and limitations are in
[`REPORT.md`](REPORT.md#sustained-event-operational-hardening--25-july-2026).

**Current immutable deployment acceptance** (20 July 2026) used two web replicas,
one singleton control replica, PostgreSQL 18.4, Redis, Caddy, 100 Jeopardy teams,
400 A&D/KotH teams, and 80 real BYOC tunnels. The exact
`rsctf-local:deploy-20260720-1` image served 627,022 requests at 1,995.612
requests/s over the five-minute fixed load. All 627,618 checks passed, with zero
unexpected non-2xx responses, zero server 5xx, zero PostgreSQL deadlocks, zero
restarts or OOM kills, and clean duplicate, overlap, cadence, evidence, and
cleanup gates. Expected quota enforcement accounted for 179,875 HTTP 429
responses (28.687%). The run also exercised 36 real container lifecycle
operations, attachment upload/download, 80 scoped KotH captures, five crown
cycles, stale-capability rejection, and two confirmed acquisitions.

The final proxy policy addresses a separate mutation-only Caddy failure found by
two strict pre-acceptance runs. Reads and stateful network routes retain pooled
upstreams, while ordinary `POST`, `PUT`, `PATCH`, and `DELETE` requests use the
dynamic Docker-DNS transport with keepalive disabled; ambiguous mutations are
not blindly retried. A focused 120-second POST storm served 143,429 requests at
1,195.195 requests/s with zero proxy 5xx and an 8.75 ms p95, and the full
lifecycle recorded no Caddy 5xx or closed-idle errors. The accepted image ID,
binary hash, Caddy digest, endpoint distributions, resource series, and complete
failure-to-acceptance sequence are in
[`REPORT.md`](REPORT.md#final-immutable-two-replica-lifecycle-acceptance--20-july-2026).

The original 19 July diagnosis remains relevant: `/admin/teams` changed from a
502 in 3,143.541 ms to a 200 in 54.955 ms, and repository rescans now update
challenges in place by stable manifest identity while preserving solves, first
solves, IDs, counters, attachments, and runtime evidence. Solve rows already
removed by the former delete/recreate sync cannot be reconstructed without a
backup. The earlier fixed-rate replica-churn and Redis-outage comparisons remain
documented in
[`REPORT.md`](REPORT.md#repository-sync-and-event-integrity-acceptance--19-july-2026).
The 20 July acceptance adds no optimization-ledger row because it is correctness
work without a same-harness before/after CPU bracket.

**Earlier replicated player-load baseline** (`npm run player`, 16 July 2026): two
web replicas plus singleton control, 400 A&D/KotH teams, 100 Jeopardy teams,
`RATE=70 VUS=400 DURATION=300s`, and public TLS. The final measured campaign
image sustained **429.70 req/s** with **0 failed requests, 0 server 5xx, and
clean integrity**.
Overall HTTP p95 was **6.88 ms** and combined-board p95 was **7.44 ms**. At the
same rate and fixture shape, seven optimizations reduced measured stack CPU from
345.88 to 232.48 CPU-seconds (**−32.79%**). See the full endpoint distributions,
resource series, image digests, SQL evidence, and limitations in
[`REPORT.md`](REPORT.md#fixed-rate-replicated-hot-path-optimization-campaign--16-july-2026).

The exact final image from that campaign also passed the comprehensive lifecycle gate at
86.35 req/s for five minutes: zero 5xx, zero invalid A&D/KotH models, 513/513
liveness and readiness probes, all integrity checks clean, 20/20 BYOC delivery
and checker verification, and complete container, attachment, capture,
crown-cycle, and stale-token coverage. This is functional acceptance, not an
extra row in the fixed-rate optimization ledger; details and the two retained
diagnostic attempts are in [`REPORT.md`](REPORT.md#final-exact-image-lifecycle-acceptance).

An earlier 19 July singleton campaign used 100 distinct player tokens at
`RATE=20 VUS=128 DURATION=60s`: 7,552 requests completed at 117.057 requests/s
with zero failed requests, server 5xx responses, or semantic board errors.
Against the same-shape operational candidate, overall HTTP p95 improved
8.236 → 5.768 ms (−30.0%), combined-board p95 improved 6.972 → 4.411 ms
(−36.7%), and sampled whole-stack CPU fell 31.82 → 29.10% of one core
(−8.5%). The representative lifecycle rerun also passed every integrity gate
at 86.340 requests/s with 4/4 live checker-verified tunnels, a 100-team frozen
roster, zero 5xx, 319/319 liveness/readiness probes, real container and asset
operations, a confirmed KotH acquisition, and stale-token rejection. This
bundled operational comparison has no causal optimization-ledger row; exact
endpoint distributions, the CPU/RAM series, image identities, saturation
diagnostic, harness corrections, and limitations are in
[`REPORT.md`](REPORT.md#historical-singleton-operational-acceptance--19-july-2026).

The 24 July production admin-instance ownership rollout also has a retained fixed-rate
diagnostic. All three 30-request passes completed at one request/s with zero 429/5xx;
the new set-based projection reduced the live row from four SQL statements to two and
bounded a page at two statements instead of up to `2 + 4N`. Its p95 moved from
11.352 ms to 21.118/29.599 ms, while two-web CPU moved from 1.275 CPU-seconds to
1.135/2.019 CPU-seconds. The opposite candidate CPU movements show that this tiny
production load is dominated by ambient event work, so no causal performance win and no
optimization-ledger row is claimed. Exact artifacts, distributions, rollout findings,
and the live ownership assertion are in
[`REPORT.md`](REPORT.md#production-admin-instance-ownership-rollout--24-july-2026).

### Optimization ledger

#### Architecture HTTP/exporter comparison — 27 October 2026

`architecture-platform.mjs` owns disposable databases, Redis and temporary
application processes. It acquires the shared build/benchmark lock, migrates each
revision, clones one fixture for identical inputs, alternates three samples per
revision, and checks authenticated metrics and a real Redis stop/start. Use Linux,
Docker, k6 2.0.0 and separately saved optimized binaries from the exact revisions
in [the report](REPORT.md#architecture-api-after-idle-poll-correction--27-october-2026).
Build each through `scripts/bounded-cargo.sh build --release --locked --bin rsctf`;
copy its executable before building the other worktree. Clear the local protocol
package's release artifacts through the wrapper when switching worktrees so
Cargo cannot reuse the other checkout's same-version protocol library.

Build the disposable runtime tools image with the host's combined CA bundle:

```sh
docker build --secret id=system_ca,src=/etc/ssl/certs/ca-certificates.crt \
  -t rsctf-architecture-runtime:local tests/load/architecture-runtime
ARCHITECTURE_BASELINE_BINARY=/absolute/baseline-rsctf \
ARCHITECTURE_CANDIDATE_BINARY=/absolute/candidate-rsctf \
ARCHITECTURE_CANDIDATE_REVISION=5ebecd70eb844b4ee23e4a81eab987f2788e5344 \
PG_CONTAINER=rsctf-architecture-pg \
ARCHITECTURE_DOCKER_NETWORK=rsctf-architecture-test \
ARCHITECTURE_DATABASE_PASSWORD="$ARCHITECTURE_TEST_PASSWORD" \
ARCHITECTURE_ROLE=development node tests/load/architecture-platform.mjs
```

The existing disposable PostgreSQL must be reachable as `architecture-pg:5432`
on that network and as `127.0.0.1:55432` from the host; dedicated override variables
in the runner support another alias/host port. It refuses a PostgreSQL container
without the `rsctf-architecture-` prefix and writes its owned files under
`/workspace`. The runtime image and Redis 7 Alpine image must already be available.
Development is an explicit API-only measurement scope; the default `all` profile
requires working checker confinement and uses an isolated privileged network
namespace. Neither profile is a VPN or external-worker acceptance test.

After correcting empty control-job polling, median HTTP p95 was 4.95 ms versus
5.27 ms and mean app CPU 7.34% versus 7.88% at 100 requests/s. PostgreSQL CPU
remained 8.5% higher; this is not a database CPU saving. The complete six-run JSON,
integrity evidence, exporter and outage samples are in `results/architecture-platform.json`.
The earlier regression remains in `results/architecture-platform-initial.json`.
Exporter p95 was 0.861 ms at 100 scrapes/s with 186 bounded series. The separate `metrics-scrape`
npm command accepts a loopback `TARGET`, selected `METRICS_APP_PID`, disposable
`PG_CONTAINER`, strong `RSCTF_METRICS_TOKEN` and `SUMMARY_JSON`.

#### Checker publication lock comparison — 27 October 2026

Build and run the real preparation/publication component comparison against a
disposable PostgreSQL service:

```sh
scripts/bounded-cargo.sh build --release --locked \
  --manifest-path tests/load/checker-audit/Cargo.toml
RSCTF_TEST_DATABASE_URL=postgres://postgres:fixture@127.0.0.1:55432/fixture \
CHECKER_AUDIT_PG_CONTAINER=your-disposable-postgres \
  node tests/load/checker-audit.mjs
```

The runner requires Linux, `taskset`, Docker inspection access, and `/usr/bin/python3`
with venv/pip support. It creates isolated schemas and `rsctf-checker-audit-*`
temporary directories, then removes its own fixtures after successful samples.
Failed clients can leave those owned fixtures for diagnosis. It neither starts nor
stops the supplied database container. The default is 12 imports at one scheduled
import/second, four admitted importers, four pooled connections, and three
alternating repetitions on two CPUs. `CHECKER_AUDIT_OPERATIONS` and
`CHECKER_AUDIT_RATE` can change the identical offered load for both modes.

[The measured comparison](REPORT.md#checker-publication--27-october-2026) passed
72 checker executions and source readbacks. Median publication p95 fell from
9.26 to 2.05 seconds, and lock hold p95 from 1.93 seconds to 2.51 milliseconds.
Concurrent CPU use increased from 1.01 to 1.75 cores; this change frees database
connections and lowers queueing rather than reducing Python preparation work.
The raw result includes full latency distributions, pool occupancy, parent/child
CPU and memory, PostgreSQL samples, and source/executable hashes. This is a
component benchmark without HTTP or external dependency downloads.

#### Bounded file upload comparison — 27 October 2026

`storage-audit.mjs` compiles and exercises the production Local/S3 implementations
through their buffered and file-based APIs. Build and run from the repository root:

```sh
scripts/bounded-cargo.sh build --release --locked \
  --manifest-path tests/load/storage-audit/Cargo.toml
SUMMARY_JSON=tests/load/results/architecture-storage.json \
  node tests/load/storage-audit.mjs
```

The runner requires a locally cached `rustfs/rustfs:latest` image (override with
`STORAGE_AUDIT_S3_IMAGE`), records its immutable image ID, and creates a fresh
loopback-only disposable S3 container per sample. It removes that container and
its anonymous data volume afterward; it does not use production credentials or
buckets. Allow at least 3 GiB free disk for the default 64 MiB fixture. A failed
client can leave its uniquely named `rsctf-storage-audit-*` temporary directory;
the runner still removes its own S3 service. No other containers are removed.

Each scenario runs three times in alternating order at two scheduled uploads/s
for six seconds. Files have unique 16-byte headers and otherwise sparse zeros;
transfers are uncompressed. Cold means an absent destination hash, and warm
means an already-published hash. The fixture measures bounded buffering, hashing,
publication, and deduplication costs, rather than real capture-disk throughput.
Every result is fully streamed, hashed, and deleted after the measurement window.
The runner records complete latency distributions, client CPU/RSS and Linux I/O
counters, S3 request counts and transferred bytes, and source/executable hashes.
It holds the shared build lock during measurements. Source size, arrival rate,
and operation count can be changed with `STORAGE_AUDIT_MIB`, `STORAGE_AUDIT_RATE`,
and `STORAGE_AUDIT_OPERATIONS`; compare both APIs under identical settings.

The local file API also fsyncs its file and directories, unlike the buffered
baseline. S3/proxy resource usage and durable database references are outside
this component comparison; platform HTTP and capture-offload tests remain separate.
The [measured comparison](REPORT.md#bounded-file-uploads--27-october-2026)
passed 288 uploads with exact readback. Cold local RSS fell from 132.23 to
5.75 MiB; duplicate S3 uploads sent no payload and their median p95 fell from
443.60 to 50.21 ms. Cold S3 p95 increased from 480.15 to 544.14 ms and requires
11 requests per object instead of one. This is a memory/deduplication tradeoff,
not a general upload-throughput improvement.

#### Client cache memory and expired-record catch-up — 26 October 2026

`client-retention-audit.mjs` compares the v0.1.145 cache with the production
candidate module at 100 responses/second and 1,000 hot-key reads/second. Each
trial starts a fresh process and uses AB/BA ordering. It also runs the actual
cleanup engine in an isolated optimized Rust executable against disposable
PostgreSQL, using ten passes at one pass/second. This accelerates the production
30-second schedule; it measures work per pass, not platform HTTP throughput.

```sh
scripts/bounded-cargo.sh build --release --locked \
  --manifest-path tests/load/retention-audit/Cargo.toml

RSCTF_TEST_DATABASE_URL=postgresql://postgres:postgres@127.0.0.1:5432/rsctf_test \
PG_CONTAINER=your-disposable-postgres \
RSCTF_RETENTION_AUDIT_BIN="$(git rev-parse --path-format=absolute --git-common-dir)/rsctf-target/release/rsctf-retention-audit" \
SUMMARY_DIR=/tmp/rsctf-client-retention-audit \
scripts/bounded-frontend.sh exec node ../tests/load/client-retention-audit.mjs
```

The database driver creates and drops only its own unique schema. The optional
`PG_CONTAINER` selects a local managed Docker container for CPU/RAM sampling;
omit it when using a native PostgreSQL service. `SUMMARY_DIR` retains raw timing
samples, full latency summaries, CPU/heap measurements, and source/binary hashes.
The cache-only comparison can run without `RSCTF_RETENTION_AUDIT_BIN`.

The retained experiment reduced post-GC cache-process heap by about 85% and
preserved the synthetic hot key. Cleanup removed eight times as many expired
rows per pass. Cache CPU and cleanup latency increased; no HTTP latency or
server CPU improvement is claimed. See [the report](REPORT.md#client-cache-memory-and-expired-record-catch-up--26-october-2026)
and [machine-readable results](results/client-retention-v146.json).

#### Bounded scoreboard pages

`npm run scoreboard-page` compares the retained full response with its 30-team
projection using the same release binary, database, host, fixed request rate, and
account cohort. It checks all page rows against the canonical board, duplicate
first solves, the CTFtime feed, and exact `healthz` before/after the run. Full
latency distributions and application/PostgreSQL CPU/RAM samples are retained.
This is an API-contract comparison, not a claim that rendering or caching alone
made every platform operation faster.

Use a dedicated empty migrated database. The seed refuses a nonempty database:

```sh
SCOREBOARD_DISPOSABLE_SEED=1 TEAMS=500 PG_CONTAINER=rsctf-benchmark-pg \
  npm run scoreboard-page-seed

# Use the printed GAME, a live native release-process PID, and the same settings
# for full/page, followed by a CONDITIONAL=1 pair. Keep the JWT secret in the
# existing environment; do not put real credentials in reports or command logs.
GAME=1 TEAMS=500 RATE=10 VUS=8 DURATION=30s \
  SCOREBOARD_APP_PID=1234 PG_CONTAINER=rsctf-benchmark-pg \
  SCOREBOARD_CASE=full SUMMARY_JSON=/tmp/scoreboard-full.json npm run scoreboard-page
```

Repeat with `SCOREBOARD_CASE=page`, and then both with `CONDITIONAL=1`.
Set `MULTIFLAG_SCOREBOARD=1` when seeding to exercise Required challenges with
two and three flags and a mixture of partial and complete team progress.
Start at a rate the load generator can sustain: k6 parses each complete JSON
body, which can consume more CPU than the cached API. A dropped-arrival run
fails acceptance and must be kept separate from matched successful trials.
Read-ahead comparisons require the same release binary restarted with only
`RSCTF_SCOREBOARD_BACKGROUND_REFRESH` changed; report the additional scoring/DB
work as well as latency. Remove the dedicated database/Redis containers and
disposable files after the campaign; the runner deliberately does not delete
fixture rows between matched runs. Results belong in `REPORT.md` with their
limits before adding a measured optimization-ledger entry.

With the same disposable player token, exercise real keyboard pagination, server
search without losing focus, team lookup outside the loaded page, and 320px
pagination. The interaction test introduces 250ms network latency to expose
transient loading behavior and rejects any full-board download:

It also simulates live score changes that move a selected team off the page.
Desktop and compact dialogs must stay open until explicitly closed and must
not reopen when that team returns. Only the test browser's response is changed;
the fixture and its scores remain untouched.

```sh
RSCTF_VISUAL_TARGET=http://127.0.0.1:18189 RSCTF_VISUAL_GAME_ID=1 \
  RSCTF_VISUAL_PLAYER_JWT_FILE=/tmp/disposable-player.jwt \
  scripts/bounded-frontend.sh exec node ../tests/visual/scoreboard-page.mjs
```

The 4 October release-compiler experiment is reported in
[`REPORT.md`](REPORT.md#release-compiler-runtime-acceptance--4-october-2026).
Both the root-only and global ThinLTO/16 candidates failed the frozen runtime
regression limits despite faster compilation, so neither is an accepted
optimization row. Production retains the original fat-LTO/one-unit profile.

The 3 October globe comparison uses production frontend builds, the same host,
Chromium, 49-team/12-island fixture, 12-second observation windows and two island
selections per second. Browser frame cadence is separate from server throughput.
Run the browser workload through the bounded frontend wrapper:

```sh
RSCTF_ANIMATION_OUTPUT=visual-audit-output/arena-animation-candidate \
  scripts/bounded-frontend.sh exec bash -c 'cd .. && exec node tests/visual/arena-animation.mjs'
```

`tests/visual/arena-animation.mjs` requires a loopback production frontend build
(default `http://127.0.0.1:18080`), intercepts all game APIs with the same read-only
fixture, and exports avg/p50/p90/p95/p99/max frame intervals, camera steps,
long tasks, renderer task time, heap use and roster integrity. The browser is
software-rendered; these measurements do not promise an FPS on every device.
The `arena-read` companion uses k6's `constant-arrival-rate` at 2 requests/s for
30 seconds, with no credentials or mutations. `TARGET`, `GAME`, `SUMMARY_JSON`
and optional `ARENA_RESOURCE_CONTAINERS` choose the scoped acceptance target.
It checks exact `healthz`, public-board identities and duplicate-free rosters
before/after, and saves application/PostgreSQL CPU/RAM samples beside the k6
summary. This is a production health guardrail, not a server optimization claim.

All 16 July rows compare adjacent images with the common workload above. The
max-batch 19 July row is a frozen pre-submit-fence campaign using the isolated
A&D harness documented in
[`REPORT.md`](REPORT.md#attack-defense-max-batch-hardening-and-fixed-rate-optimization--19-july-2026);
the 1 August row uses the production polled-read harness documented in
[`REPORT.md`](REPORT.md#equal-weight-overall-scoreboard-acceptance--1-august-2026).
The 13 August row uses the pinned-core Overall-only harness documented in
[`REPORT.md`](REPORT.md#locked-challenge-budget-overall-scoring--13-august-2026);
both optimized binaries used the same restored database, cache warm-up, 1,000
identities, 100 requests/s, and 60-second measurement window.
The A&D publication row uses the same five-minute production lifecycle shape
on both adjacent release images; its directly affected metric is the durable
flag-publication lag rather than aggregate closed-loop request throughput.
The 4 August capability row uses the same-runtime adjacent player harness in
[`REPORT.md`](REPORT.md#event-stable-leaderboard-capability-rollout--4-august-2026);
both sides completed the same 301 scheduled iterations after a cold Redis start.
The 3 September client row uses the same-host Chromium harness, ten cold-cache
documents per build, 180 ms latency, and 200 Kbit/s throughput. Its paired
fixed-rate HTTP run is a production health guardrail; no backend CPU reduction
is inferred from a frontend-only route-module change.
Their held throughput and CPU windows are not comparable to the replicated
player-load rows. App CPU is both web replicas plus control for the 16 July
campaign and the single web-only rsctf container for the 19 July campaign;
stack CPU adds PostgreSQL and Redis. The Caddy and Redis incident rows compare
the same fixed scheduler setting before and after, but CPU was not bracketed and
is therefore shown as unavailable. A row is retained even when one secondary
metric regresses, so the ledger does not hide the cost of an optimization.

| Date | Change | Held-rate throughput | Direct work reduction | App CPU-s | Stack CPU-s | Relevant p95 | Result |
| --- | --- | ---: | --- | ---: | ---: | ---: | --- |
| 2026-10-25 | Bounded 30-team Jeopardy scoreboard pages | 10 → 10 req/s; two fresh trials each | gzip about 47,067 → 5,716 B (-87.86%); JSON -91.18% | — | — | Mean fresh-read p95 9.282 → 6.032 ms (-35.01%) | 0 errors/drops/integrity changes; app CPU +9.4%, PostgreSQL CPU +59.8%, fresh p99 +9.6%; scope and full costs in REPORT.md |
| 2026-10-25 | Opt-in scoreboard read-ahead | 1 → 1 req/s; one 60-second pair | Rebuilds 11 → 17; extra work disclosed | — | — | Full-board p95 68.248 → 20.928 ms | App CPU +2.1%, peak memory +4.1%, Redis input 2.40x; remains off by default; idle expiry passes |
| 2026-10-04 | Immersive scenery / cached world meshes and ocean | 2 → 2 country selections/s | One baseline / two final trials; lower renderer task time in all phases, no server throughput claim | — | — | Desktop rotation frame p95 33.30 → 16.80 ms in final 1; mobile focus p95 16.80 ms in both final trials | 0 browser/integrity errors; desktop worst-frame regressions, heap variation and pre-detail-limit attempt disclosed in REPORT.md |
| 2026-10-04 | Detailed terrain / coordinated towns, shared lighting palette and early face culling | 2 → 2 country selections/s | One baseline / two final trials; added detail increases renderer work, no speed claim | — | — | Mobile frame p95 16.80 ms; desktop 33.30–33.40 ms in both final trials | 0 browser/integrity errors; pre-culling failure and final slow-frame/heap tradeoffs retained in REPORT.md |
| 2026-10-04 | Spherical limb clipping / borders / settlements (visual acceptance) | 2 → 2 country selections/s | No optimization claim; maximum 24 settlements / 120 buildings | — | — | Desktop rotation frame p95 16.80 → 33.30 ms; mobile focus max 33.50 → 100.00 ms | 0 browser/integrity errors; extra render cost and worse tails disclosed in REPORT.md; 313,776 independent surface checks pass |
| 2026-10-04 | Procedural category continents / challenge countries (visual acceptance) | 2 → 2 country selections/s | No optimization claim; membership-keyed geometry, richer coastlines and labels | — | — | Rotation frame p95 16.80 → 16.80 ms; desktop focus 16.80 → 33.30 ms | 0 browser/integrity errors; worse focus tail, task cost and heap variation disclosed in REPORT.md |
| 2026-10-03 | Smooth arena camera and bounded globe rendering | 2 → 2 island selections/s | Canvas allocation on each repaint → only on size change; retained geometry/routes | — | — | Desktop steady globe updates 66.70 → 16.80 ms; 390px 33.40 → 16.80 ms | 0 browser/integrity errors; extra focus task time and heap variation disclosed in REPORT.md |
| 2026-07-16 | Batch authenticated limiter policies | 429.20 → 429.72 req/s | Redis commands −12.01% | 157.47 → 155.20 | 345.88 → 339.48 | HTTP 9.13 → 9.17 ms | 0 5xx; clean |
| 2026-07-16 | Cache KotH lifecycle with round fencing | 429.72 → 429.34 req/s | SQL calls −98.52% | 155.20 → 151.51 | 339.48 → 316.10 | KotH State 9.20 → 7.83 ms | 0 5xx; clean |
| 2026-07-16 | Set-based closing-SLA evidence query | 429.34 → 429.11 req/s | Snapshot median −57.31% | 151.51 → 150.92 | 316.10 → 309.80 | HTTP 9.32 → 8.97 ms | 0 5xx; clean |
| 2026-07-16 | Fetch the A&D State live tail in one query | 429.11 → 429.46 req/s | Tail statements −75.02% | 150.92 → 148.25 | 309.80 → 301.35 | A&D State 12.85 → 10.51 ms | 0 5xx; clean |
| 2026-07-16 | Coalesce and batch activity writes | 429.46 → 429.44 req/s | Update statements −93.54% | 148.25 → 152.78 | 301.35 → 295.48 | HTTP 8.80 → 9.02 ms | 0 5xx; clean |
| 2026-07-16 | Cache narrow KotH eligibility sets | 429.44 → 429.41 req/s | Challenge-query calls −99.10% | 152.78 → 126.42 | 295.48 → 244.08 | KotH token 9.21 → 6.61 ms | 0 5xx; clean |
| 2026-07-16 | Replace two participation reads with one join | 429.41 → 429.70 req/s | Statements −51.73% | 126.42 → 121.14 | 244.08 → 232.48 | HTTP 7.30 → 6.88 ms | 0 5xx; clean |
| 2026-07-19 | Memoize repeated A&D batch work and bound victim lookup | 1 → 1 batch/s target | Adjudications 100 → 1/repeated batch | 6.033 → 0.135 | 20.742 → 0.850 | Repeated-batch 694.49 → 38.74 ms | 0 429/5xx; attacks 107 → 107; unknown p95 +6.42% |
| 2026-07-19 | Refresh Caddy Docker DNS and retry replica connection failures | 20 → 20 iterations/s target | Retired-address 5xx 800 → 0; drops 33 → 0 | — | — | HTTP 3,001.818 → 7.521 ms | 0 5xx after; over-quota 429 retained |
| 2026-07-19 | Bound Redis commands and fall back to the local limiter during outage | 1 → 1 request/s target | Outage responses 15/15 → 16/16 expected 400 | — | — | HTTP 18,084.879 → 207.823 ms | 0 drops after; recovered without restart |
| 2026-08-01 | Precompress cached Overall scoreboard representations | 299.929 → 299.996 req/s | Overall wire bytes 39,076 → 987 gzip (-97.47%) | — | — | Overall board 78.88 → 19.32 ms | 0 drops/429/non-200/5xx; 2,999/2,999 compressed and valid |
| 2026-08-02 | Bound Jeopardy evidence reads to canonical `FirstSolves` | 5.067 → 5.067 tx/s target | Rows/query 40,000 → 2,000 (-95.0%) | — | — | Query 116.35 → 27.35 ms (-76.5%) | PostgreSQL CPU 24.72% → 7.88% (-68.1%); 0 failures |
| 2026-08-02 | Start A&D publication concurrently with the independent KotH transition | Same 400-VU/4-tunnel/300-s shape; 3,796.390 → 3,840.847 req/s observed | Unpublished/late rounds 1 → 0 | — | — | Publication 9.638 → 5.662 s (-41.3%) | Maximum 10.453 → 5.703 s; 0 5xx/integrity failures after |
| 2026-08-04 | Event-stable Leaderboard capabilities with a primary-key token read | 10 → 10 iterations/s target; 301 → 301 completed | API token fill: crown/target join → PK lookup; 20/20 values preserved | 7.435 → 8.133 (+9.4%) | 31.299 → 21.454 (-31.5%) | KotH token 179.49 → 46.28 ms (-74.2%) | App CPU regression disclosed; DB -45.7%, Redis -40.5%; 0 errors/5xx/invalid boards |
| 2026-08-13 | Weight Overall by locked challenge counts; allocation-free semantic validation | 100.010 → 99.994 req/s | Server query count unchanged; validator per-team arrays 4 → 0 | 11.328 → 9.960 | — | Overall 41.145 → 32.786 ms | 0 failures/drops; RSS +4.636 MiB disclosed; shared-host observation |
| 2026-09-03 | Bounded lazy route-module prefetch | 10 → 10 controlled browser trials | `/games` route ready before activation; at most 2 sequential background modules | — | — | Click-ready p50 784.2 → 64.1 ms (-91.8%) | p95 804.9 → 108.1 ms; +1.61 KiB gzip entry; fixed-rate feed 0 drops/5xx |

At the same one-batch/s load, the 100-distinct-known case also improved: p95
790.76 → 367.97 ms and stack CPU 21.644 → 10.811 CPU-seconds. The
distinct-unknown control regressed to p95 68.92 → 73.35 ms and stack CPU 1.757
→ 2.079 CPU-seconds because the miss now performs the authoritative active
service eligibility lookup. Full trial distributions, exact image/binary
digests, fixture controls, and the two-replica limiter drill are retained in the
report rather than compressed into the ledger row.

The Caddy row's 20-identity run intentionally exceeded the authenticated
per-user quota; its 429 responses are disclosed and the row claims only the
retired-upstream 5xx/drop/p95 change. The Redis row compares the same scheduled
arrival rate: the old requests blocked long enough that k6 drained at only
0.509901 requests/s, so it is not presented as an achieved-throughput win. No
CPU claim is inferred for either incident row.

The Overall row's uncompressed pass crossed one observed host/Redis scheduling
pause, so the p95 change is retained as an observation rather than attributed
entirely to compression. The byte reduction is exact and causal. CPU is shown
as unavailable because a later audit found that the legacy `docker stats`
sampler extended beyond the k6 window; inventing a bracketed CPU comparison
from those samples would be misleading. The clean after pass's aggregate p95
of 20.646 ms was within 1.18% of the pre-feature `v0.1.32` production control
while doing the new Overall calculation. A deliberately tighter sampler also
confirmed that a host/Redis stall degraded latency but did not cause a drop,
429, non-200, 5xx, invalid board, or uncompressed board; its perturbed numbers
are disclosed in the full report and excluded from this ledger.

### Historical comparison

| Date | Change and fixed load | Throughput | rsctf CPU time | Whole-stack CPU time | Board p95 | 5xx |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 2026-07-13 | KotH query/serialization refactor; game 119, `RATE=20 VUS=60 DURATION=60s npm run player` | 120.44 → 120.71 req/s | 6.84 → 5.41 CPU-s (−20.9%) | 9.68 → 9.52 CPU-s (−1.7%) | 49.11 → 47.19 ms | 0 → 0 |

That localhost comparison was dominated by expected rate-limit responses because the
direct `:8080` source is not the configured trusted proxy; it is retained only as a
same-rate CPU/throughput comparison. Functional acceptance comes from the lifecycle gate,
which exercises confirmed capture, reset, stale-token rejection, and integrity checks.

### Standalone BYOC fleet and reconnect safety

Diagnostic runs keep `nginx:alpine` as the shared-target default and select the relay
agent from the running server's immutable companion label, but still require exactly
`N` distinct Accepted participations, relay containers, registered tunnels, and listener
endpoints. Partial
startup and cleanup failure are fatal. Set a unique `RSCTF_BYOC_RUN_ID` when multiple
harnesses can share one Docker daemon; resource names and ownership labels are then
disjoint even when the runs target the same game.

A reportable `byoc` or `busy` run must pin both images by repository digest or local
Docker image ID. It changes the k6 gates to exactly zero server 5xx, non-200 responses,
and network/HTTP failures; the Node runner also rejects a non-zero k6 exit status.

```sh
export RSCTF_BYOC_RUN_ID=accept-byoc-20260720
export RSCTF_BYOC_AGENT_IMAGE='ghcr.io/example/rsctf-byoc-agent@sha256:<64-hex-digest>'
export RSCTF_BYOC_SERVICE_IMAGE='nginx@sha256:<64-hex-digest>'
RSCTF_ACCEPTANCE_REPORTABLE=1 N=60 VUS=250 DURATION=60s npm run byoc
```

`worst-case` restarts one named web replica, so it additionally requires an exact
acknowledgement. The target must inspect as a running Compose `rsctf` service. Reportable
runs also bind it to `COMPOSE_PROJECT_NAME` and to the same in-container
`RSCTF_ADMIN_LIFECYCLE_MARKER` used by the disposable admin/edit gates. The restart
command, post-restart Docker identity/`StartedAt`, relay logs, and server fatal-log command
are all checked. Completion requires exactly `N` database registrations plus a fresh
`tunnel connected` record from every one of the `N` run-owned agents.

```sh
export RSCTF_CONTAINER=rsctf-test-rsctf-1
export CONFIRM_RSCTF_RESTART="$RSCTF_CONTAINER"
export COMPOSE_PROJECT_NAME=rsctf-test
export ADMIN_LIFECYCLE_STACK_MARKER=isolated-stack-20260720
RSCTF_ACCEPTANCE_REPORTABLE=1 N=120 npm run worst-case
```

Never use `worst-case` against production: its acknowledged action deliberately restarts
the selected container. The `HOSTPORT` health target should address the same disposable
stack through the path whose restart behavior is being measured.

**BYOC scale — idle** (`npm run byoc`, `npm run scale`): idle tunnels are cheap and
**linear** at ~0.08 % CPU/tunnel (median of many samples, 30→300: 3.4 % → 10.5 % → 20 %;
300 idle tunnels = 0.2 of one core), a few MiB each — each tunnel's re-drive is lock-free
and touches no shared state, so there is no O(N²) site (an earlier "sub-linear / 60→120
jump" was single-sample noise). Requests route cleanly through the tunnels (k6:
**~4 700 req/s, 0 non-200, 0 5xx**). The real ceiling isn't idle — it's the **per-tick
checker sweep**: one `'S'` probe per BYOC service each tick, concurrency capped at 8, so it
_lengthens_ rather than heats (~6 cores for its burst at 300 services, idle between ticks).

**BYOC under attack traffic** (`npm run busy`; `NOKEEPALIVE=1` = a fresh `'S'` stream per
request — the realistic pattern, since HTTP keep-alive doesn't persist across the tunnel):
a busy tunnel costs **~0.8 % CPU/tunnel, ~9× the idle floor**. rsctf serves **3,400
churn-req/s through 80 tunnels at ~0.7 cores, 0 errors, p99 271 ms**. Pushed to ~5,000
req/s (120 tunnels, 1200 VUs) throughput plateaus and the excess is shed as
**transport-level failures (0 % 5xx, ~50 % non-200) while rsctf CPU stays ~71 %** — the
limit is the connection-churn rate (OS TIME_WAIT / ephemeral ports), not rsctf compute.
rsctf never errors or falls over; it backpressures. Not a DoS.

**Worst case — reconnect storm** (`npm run worst-case`, 120 tunnels): restarting rsctf
drops every tunnel; the agents reconnect on their 3 s backoff. rsctf **stays
responsive** — healthz p95 **3 ms**, peak CPU ~10 %, RAM ~205 MiB (bounded by the
16 MiB/tunnel yamux window cap), all 120 re-registered in ~12 s, **0 panics**. The only
failures are the ~1–2 s restart downtime itself, not the reconnect load. So legitimate
BYOC at scale is **not a DoS vector** — the storm is absorbed. (An attacker can't forge
it: each agent capability needs both the game secret and that Accepted team's rotatable
secret, and the server revalidates the live participation.)

Push harder with `N`, `VUS`, `DURATION`; the signals to watch are `server_5xx` (must
stay ~0), healthz responsiveness during a storm, and duplicate rounds/KotH rows.

## Whole-platform lifecycle (`npm run provision` → `npm run lifecycle`)

The realistic full-event test: two seeded events (a Jeopardy game + a combined A&D/KotH
game), hundreds of teams, and every user journey at once — register→login→team→join
(live), jeopardy poll/detail/submit, A&D state/targets/submit/board, KotH board/token/
state, anonymous browsing, an admin monitor feed, and a concurrent same-flag dedup burst.

- `applib.mjs` — organizer setup (`/api/edit`), atomic bulk cohort SQL seed, official epoch
  readiness assertions, live auth/team/join, namespaced teardown (`@load.test` / `LT_` /
  fresh game ids — never touches games 9/10).
- `team-clients.mjs` — creates, monitors, and safely removes the distributed per-team
  WireGuard+k6 clients used by realistic A&D event runs. Each client mints an official
  `ad_` automation token and uses it for target polling and captured-flag submission;
  user-only state remains authenticated by its session JWT. The start barrier verifies
  a handshake for every exact expected WireGuard public key, rather than accepting an
  equal count of unrelated peers.
- `k6/team-event.js` validates the A&D state readiness contract and waits while
  `flagsReady` is false. Synchronization waits are recorded as `flag_sync_waits`, not
  VPN failures, and clients never attack a flag left over from the previous round.
  The zero-tolerance `server_5xx`, `unexpected_non_2xx`, and `request_timeout` gates
  cover only RSCTF API calls after one bounded retry of a transient GET (timeout, 429,
  or 5xx). Schema-v9 evidence retains first failures, retry attempts, recoveries, and
  exhaustions instead of hiding them. A failed idempotent VPN flag read is likewise
  retried once after 100 ms; `vpn_first_attempt_failure` and `vpn_retry_attempts` retain
  that transient evidence, while `vpn_attack_failure` remains the zero-tolerance
  post-retry gate.
- `provision.mjs` — stands the two events up, installs a prepared exact checker, seeds
  `TEAMS_JEO`/`TEAMS_AD`, then waits for the automatic scheduler to freeze the complete
  A&D roster and settle the current publication pipeline → `.lifecycle-state.json` or
  its tagged variant. New fixtures remain future-dated while every scoring-affecting
  challenge and game setting is configured, then move to their historical live window
  in one final schedule mutation. This models the organizer lifecycle without trying to
  edit immutable scoring settings after competition has begun.
  Default capacity mode does not start a relay for every seeded team. Competitive mode
  pauses official scoring, starts the complete relay and isolated-service cohort, and
  resumes scoring only after every service is reachable. `-- --down` tears the namespace
  down. It writes an atomic recovery manifest before creating resources, so a later
  teardown can find a namespace left by an interrupted provision. Provision warms durable
  finalized-epoch rollups before any timed measurement; lifecycle repeats that assertion
  after restart.
- `k6/lifecycle.js` — the multi-scenario load (onboarding / jeopardy / ad / koth / browse
  / monitor / dedupBurst), each VU on a distinct `X-Real-IP`. The fixed-rate browse
  executor reserves two VUs per requested arrival/s and may grow to five per
  arrival/s, so normal multi-second tail latency does not create an artificial
  insufficient-VU failure while the configured arrival rate remains unchanged.
- `lifecycle.mjs` — preflight (JWT secret), fail-fast checks for `startRound`, the frozen
  roster, current planted flags, and an active crown cycle, then starts exactly `FLEET`
  relays and requires a post-connect round with durable delivery and exact checker
  evidence for those selected participations. Seeded non-fleet services remain
  platform-void rather than forcing hundreds of idle relay containers. It then runs k6,
  healthz sampling, integrity checks, and teardown. Before distributed clients start,
  scoring is paused again; it resumes at their common start barrier after every expected
  WireGuard peer is authenticated. The event deadline is aligned to that barrier with a
  configurable 45-second grace (`EVENT_END_GRACE_SECONDS`). This exceeds k6's default
  30-second graceful-stop allowance, so in-flight work cannot consume the entire
  settlement window. In capacity mode, the host
  marker capture driver holds one exact cycle-scoped capability across checker rounds so
  the load covers provisional → confirmed acquisition, then switches to an eligible
  challenger after a pristine reset. Before the next valid capture it plants the revoked
  prior-cycle token and requires the marker transport to reject it in a scorable checker
  observation. In API mode, the referee instead submits simultaneous evidence for the
  whole active fleet. It deliberately omits one eligible team to prove that RSCTF writes
  a dense zero, alternates equivalent 5/10 and 5,000/10,000 native objective scales to
  verify application-side normalization, and proves the same arena runtime and event
  capability remain current after crossing a configured Crown boundary while the observer
  fetches a fresh round-bound context and signature. A scheduled Leaderboard lifecycle
  rotation is an integrity failure; health-recovery transitions are covered by database
  regressions. API acceptance also requires multiple positive teams and zero holder,
  acquisition, or cooldown state. The harness never calls the disabled manual round
  endpoint.

```sh
npm run provision                         # 300 + 300 teams by default
VUS=400 DURATION=300s KEEP=1 npm run lifecycle
npm run teardown                          # if KEEP=1 was set
```

To run the same fixed-rate capacity lifecycle through signed API observations:

```sh
KOTH_CLAIM_SOURCE=api npm run provision
KOTH_CLAIM_SOURCE=api VUS=400 DURATION=300s KEEP=1 npm run lifecycle
```

When the benchmark intentionally bypasses the public TLS proxy and targets an internal
HTTP listener, set `BROWSER_ORIGIN` to the canonical HTTPS origin. The harness replays
only the exact `RSCTF_Token` value issued by registration because a real browser
correctly withholds that `Secure` cookie from the internal HTTP URL:

```sh
TARGET=http://10.0.0.20:8080 BROWSER_ORIGIN=https://ctf.example npm run lifecycle
```

The one-time referee key is kept only in the ignored mode-`0600` lifecycle state
file and removed with the namespace. API mode still uses the real shared hill and
functional checker, but its scoring semantics are intentionally different from marker
KotH: each challenge-native finalized wave requires a fresh completion, normalizes the
official result relative to that wave's best, and names one small recurring Crown.
Omissions become explicit zero rows, and a checker round with no finalized wave is
field-void rather than a synthetic scoring opportunity. Distributed player simulation
remains marker-based because its clients exercise the hill's real player-facing capture
endpoint, not a trusted referee credential.

**Current finalized-wave acceptance** (8 August 2026): release `v0.1.43` completed a
production lifecycle with 100 Jeopardy teams, 100 mixed A&D/Leaderboard teams, 100 VUs,
and 80 real BYOC tunnels. All 814,981 requests, 204 liveness probes, 204 readiness
probes, 80 tunnel deliveries, four scorable waves, and 400 dense score rows passed with
zero 5xx, invalid boards, duplicate evidence, stale capability acceptance, or integrity
failure. A scheduler regression found during the first diagnostic allowed one event's
long round pipeline to delay another event; per-event leased tasks changed A&D cadence
drift from two to zero while an independent live Rythme event kept exact 60-second
rounds. The same-fixture v0.1.42/v0.1.43 fixed-rate gate completed an identical 301
iterations and 2,166 requests per image with zero errors. Sampled web CPU moved
9.245% → 8.432% and whole-stack CPU 28.029% → 25.025%, while the retained adjacent
HTTP p95 moved 12.746 → 28.534 ms; medians remained approximately flat and every
endpoint stayed below 39 ms p95. This is recorded as no-regression/cost evidence, not
an optimization-ledger row, because the web-only A/B does not execute the changed
control scheduler. Formula, security boundary, complete distributions, resource data,
rollout availability, and limitations are in
[`REPORT.md`](REPORT.md#finalized-wave-leaderboard-scoring-and-100-team-acceptance--8-august-2026).

### Competitive player simulation

`REALISTIC_COMPETITION=1` changes the distributed lifecycle from uniform request load
into a replayable model-v2 competition. `player-model.js` is shared by Node and k6; run
its unit tests with `npm test`. Each client receives only its own profile. Engagement and
specialty are allocated independently, so attendance is not a proxy for technical skill.
For exactly 100 teams, the engagement mix is 10 always-on, 25 committed, 45 part-time,
and 20 casual teams; offense, defense, KotH, Jeopardy, and balanced specialties each have
20 teams. Specialty offsets are constrained by a per-profile skill budget instead of
placing every ability on one strongest-to-weakest axis.

Teams alternate between active and idle 90-second session blocks and use different think
times. Every scoring round gives a player a finite action-credit budget. An attack, KotH
claim, or Jeopardy research attempt costs one credit; patching or starting an attachment
or container journey costs two. A team therefore cannot attack, defend, capture the hill,
and solve every challenge without tradeoffs. A&D target selection uses only the public scoreboard and
that team's local history of captures, patched techniques, unavailable services, and
transport failures. Rank pressure, rivalry, exploration, and a rotating scan diversify
targets without revealing another team's private profile. A player who steps away stops
making decisions, while an open browser tab keeps one low-frequency background state
refresh; this preserves realistic passive traffic without turning an idle team into a bot.

Defense changes exercise more than a successful patch response. A patch can temporarily
leave the fixture service healthy, mumbling, or offline according to the team's defense
skill and risk; exploit attempts observe that state, and the defender must spend later
credits to repair it. Every Jeopardy player sees the same public catalog, then chooses live
work from its skill, category affinity, persistence, prior attempts, and remaining credits.
There is no assigned solve count, challenge subset, winner, or unlock time. Players may
abandon a difficult problem, research without submitting, make an ordinary wrong guess,
or discover the answer. Each player independently chooses occasional Jeopardy focus
rounds and performs at most one Jeopardy action in such a round, preventing a synchronized
opening solve dump while keeping activity across the full event. Attachment and container
journeys begin only when that player chooses to spend the extra credits; created containers
are held briefly and then deleted.

KotH clients write their current scoped token through the hill's real network `/capture`
endpoint. Each team independently decides whether and when to challenge from the live
cycle state, public rank, cooldown eligibility, local observations, remaining credits,
and its own KotH skill, risk, and persistence. Different reaction delays and probabilistic
decisions create opening claims, takeovers, interrupted confirmations, and longer control
periods. Skill shifts a player toward a later one of three observation slots; independent
seeded jitter still decides the order among players in the same slot. After observing a
provisional claim, each player independently weighs a late challenge against saving its
remaining credits. The nonlinear skill term gives specialists a durable advantage without
making a decision for them. This creates contested and uncontested confirmation
opportunities without a shared truce schedule. No winner is preselected, and the
orchestrator never selects a contender or outcome. A failed network write remains
pending and is retried once on a later observation after refreshing the target. The token,
state, and target must agree on the authoritative round, and state and target must publish
the same crown-cycle generation, so a concurrent reset cannot send a player to the
destroyed hill without exposing the underlying Docker identity.
Authoritative cycle transitions must account for every pending attempt.

Competitive evidence uses schema v9. Every mandatory counter is written explicitly,
including zeroes, in an isolated directory for that run and team. The collector binds
each file to the competition run ID, event creation time, mixed and Jeopardy games, KotH
challenge, scoring-start round, frozen participation, expected filename, and generation
window. Platform first-attempt failures are split into timeout, rate-limit, and server-error
counters whose sum must match the retry ledger. A recovered 429 therefore remains visible
without failing the run, while any first-attempt platform 5xx fails its dedicated threshold.
Every iteration is classified as active or idle before its work begins. A caught runtime
error increments `iteration_runtime_errors`, is written to that team's `runner.log`, and
fails a zero-tolerance threshold. The conservation rule is `classified = completed +
runtime errors + unclassified hard-stop tail`. Because each client has exactly one VU,
only one unexplained tail iteration is allowed per client when k6 stops in-flight work;
there is no percentage-based tolerance. Every competitive team directory must retain a
regular `runner.log` of at most 1 MiB beside `summary.json`, including an empty log when no
runtime messages were emitted. Every distributed runner, including capacity mode, inherits
a POSIX file-size limit before k6 starts, so the kernel refuses writes beyond the boundary
instead of allowing the log to grow until the post-run audit. A caught iteration error
records its counter and sanitized message once, then aborts the k6 run immediately. Both
evidence collectors also reject missing, non-regular, or oversized runner logs.
A&D evidence counts one logical capture when an exact flag is discovered, records every
identical-flag replay, and requires every logical capture to end in an accepted, duplicate,
or terminal verdict. Pending submissions are retried before new attacks, even while the
player is idle or draining at event close, so unresolved captures cannot silently pass.
Per-team and fleet-wide KotH conservation checks require attempts, successes, classified
failures, claims, and pending resolutions to balance exactly.
The current checker-observed controller may spend the same finite action credits used by
other defenses to patch its hill. Patch, repair, blocked/bypassed takeover, healthy-hold,
and replacement-observed patch-loss counters are conserved separately. A healthy hold
requires an uninterrupted same-holder observation into a later scoring round plus a fresh
`/status` response from the same instance with the applied patch still healthy. After a
reset, a different instance identity proves that the old patched runtime is gone; the new
runtime may already have been patched again before that player-side sample arrives. The
post-run database gate separately validates the durable destroy, same-image create, and
functional-readiness receipt chain that establishes pristine recreation. Immediately
before a patch or repair, the client refreshes authoritative state and proceeds only when
the same round and cycle still identify it as the controller. A final network race can
still fail, so the combined operation failure rate remains capped at 25%; status-proof
failures and retained reset state remain zero-tolerance.

Settlement also waits for the post-deadline KotH cleanup receipt and proves that every
hill capability is revoked, claim and target runtime state is cleared, container
bookkeeping is gone, and enforced cooldowns are released. Finalized cycle evidence remains
intact while this mutable runtime state is removed. Jeopardy acceptance counts distinct
team/challenge first-solve pairs, not repeat submissions, and reconciles client attachment
and container counters with durable download/start/destroy events in PostgreSQL.

Acceptance does not rely on client counters alone. Baseline-scoped SQL requires broad A&D
competition, varied attacker counts, temporally distributed A&D and Jeopardy activity,
Jeopardy solve dispersion and full catalog coverage, durable KotH control/acquisitions,
leader changes, and clean duplicate/cross-cycle checks. Final A&D, KotH, and Jeopardy
boards must contain the exact roster in the platform's deterministic order with ordinal
ranks. A long, single-hill A&D run must still produce at least 20 distinct final scores
and a three-point field range; the latter reflects the fixed normalized 100-point budget
without manufacturing a winner merely to satisfy the harness. Outcome gates also check
that each technical specialty produces the expected
field-relative lift, at least 90% of defense incidents have a recorded repair, action
scarcity is observable, and attachment/container journeys complete. Late unresolved
incidents remain visible evidence instead of being erased. Health/readiness, zero unexpected API responses,
exact BYOC delivery/checker evidence, and exact WireGuard peers remain mandatory.
KotH specialty lift is evaluated only for runs of at least 30 minutes: a shorter run has
too few confirmed windows to demand that a particular cohort win without preselecting an
outcome. Its capture, control, confirmation, and leader-competition gates still apply.

Example retained one-hour setup (this is a command template, not a recorded result):

```sh
export LIFECYCLE_STATE_TAG=competitive-100
export REALISTIC_COMPETITION=1
export LIFECYCLE_ISOLATED_SERVICES=1

TEAMS_JEO=100 TEAMS_AD=100 EVENT_DURATION_SECONDS=10800 npm run provision

TARGET=https://tcp.1pc.tf FLEET=100 DURATION=1h KEEP=1 RETAIN_EVENT=1 \
  DISTRIBUTED_TEAM_CLIENTS=1 REQUIRE_ISOLATED_SERVICES=1 \
  TEAM_START_DELAY_SECONDS=90 EVENT_END_GRACE_SECONDS=45 \
  SIMULATION_SEED=rsctf-competitive-v2 \
  INTEGRATED_CHEAT_SIMULATION=1 CHEAT_AT_FRACTION=0.45 npm run lifecycle
```

With `INTEGRATED_CHEAT_SIMULATION=1`, the anti-cheat drill starts at the chosen
event-progress fraction (default `0.45`) while ordinary team clients continue playing.
Its schema-v4 result is bound to the same run, event, challenge, child-process window,
five simulated offenders, and clean-control cohort. The exact stolen-flag,
wrong-submission, raw-honeypot, risk-band, duplicate-evidence, and clean-control checks must
all pass before the result is merged into lifecycle evidence. Use a value strictly
between `0.1` and `0.9`; the drill requires at least 100 mixed-event teams.

The retained event remains available for review. Delete it only when that evidence is no
longer needed:

```sh
LIFECYCLE_STATE_TAG=competitive-100 DELETE_RETAINED_EVENT=1 npm run teardown
```

This mode is still a deterministic bot model, not a claim that bots reproduce human
adaptation, communication, mistakes, or novel exploit development. Fixture patching
now exercises patch-induced service degradation and repair, and the distributed player
path exercises Jeopardy detail, attachment, and container journeys. The generic
`k6/lifecycle.js` path remains useful for organizer setup, onboarding, anonymous browsing,
attachment upload, and other platform-wide operations that are not player decisions.

### Retained anti-cheat drill

Regular CI runs `npm run cheat-acceptance` against a freshly migrated loopback-only
PostgreSQL/Redis/application stack. That compact fixture pins the canonical 38-rule
default profile, triggers real stolen-flag, 40-wrong-attempt, and authenticated honeypot
paths, and requires the actionable submission/outbox evidence plus exact raw honeypot
telemetry before finalization and the first report read. It
then waits for the one-second CI background reconciliation interval and finalization grace,
and checks exact events, tier
ceilings, scores, bands, player verdict redaction, the complete detector-capability
inventory (including each rule's exact status and scope), exact collusion projection,
an empty abnormal-solve projection for telemetry-only fast timing, and that
`GET /cheatreport` leaves the evidence ledger unchanged. Benign
controls cover an owner submitting its own dynamic flag, 39 wrong attempts with cadence
breaks, a solved 40-attempt window, matched download/container solves on both sides of the
strict two-minute fast-solve boundary, and a correct post-game practice submission. The
fast-timing pairs must retain their matching immutable grading-time interaction snapshots,
but kinds 12–14 are telemetry-only and must create no suspicion event, report row, or score.
DirectedSolving, ClusteredRegistration, HoneypotHit, HoneypotProtocolHit, and HoneypotChain
are likewise pinned to telemetry-only Context/0 and must not appear in the suspicion
ledger. Shared-network
coverage uses password-login admission observations: a four-team address must produce
redacted, zero-score context while a five-team NAT group must be absent from both evidence
and report identity sections. Four NAT observations use the public login path. The fifth is
admitted through the public login endpoint before the configured end under the production
`Games FOR SHARE` fence; an isolated, user-scoped database latency trigger keeps that real
transaction uncommitted through the one-second grace, then releases it so the final snapshot
sees all five. A separate two-team game with no held writer proves that neither sealing nor
final-only network evidence occurs during grace. Its deadline is phase-aligned to a higher-ID
active sentinel; the sentinel's next recorded attempt proves the worker considered the ended
game during the grace window, so timer jitter cannot create a false pass. A real login initiated after the deadline
must create only global identity history. Together these controls prevent a
transient two-to-four-team prefix while a legitimate NAT population is still committing.
An `X-Real-IP`-only login is also required to resolve to the trusted loopback peer; shared
identity journeys provide explicit `X-Forwarded-For` instead.

Fixture account and helper-membership inserts in both drills use the same transaction-local
identity-neutral provisioning marker as trusted imports, while an otherwise identical
unmarked account insert must fail. A public
`/api/team/accept` journey obtains and consumes a fresh browser-fingerprint proof and commits
its admission observation with the membership transition.

The compact brute fixture seeds one mature 40-attempt/60-second window, then sends one
real public wrong-answer request to exercise the durable submission/outbox path without
waiting five minutes in CI. A separate fresh 39-attempt window must remain clean. Another
40-attempt window and its canonical suppressing solve are inserted once with immutable
historical source times; it must remain clean after a real public reconciliation kick. The
three authenticated honeypot requests use a run-unique
User-Agent and must retain exactly three raw `HoneypotHits` rows covering the exact baits.
Every row must preserve the authenticated `user_id` while keeping `game_id` and
`participation_id` null. The rows must create no evaluation job, suspicion event, report
entry, or score. TCP honeypot hits remain anonymous raw telemetry; their listener metadata
and persistence are covered by backend tests because compact CI does not start a TCP
honeypot listener.

The compact command is deliberately hard-gated by `CHEAT_ACCEPTANCE_ISOLATED=1`,
`RSCTF_SUSPICION_FINALIZE_GRACE_SECONDS=1`, a
loopback `TARGET`, a loopback `RSCTF_LOAD_DATABASE_URL` whose database name contains
`test` or `acceptance`, and an empty game table. It is destructive only to that disposable
database and is not a substitute for the full retained event drill below.

The anti-cheat scenario runs only against the fresh lifecycle namespace. It requires at
least 100 mixed-event teams and two explicit safety switches: `CHEAT_SIMULATION=1`
authorizes the controlled bad behaviour, while `KEEP=1` guarantees the event remains
available for review.

```sh
TEAMS_JEO=20 TEAMS_AD=100 EVENT_DURATION_SECONDS=86400 npm run provision
# Start while at least six minutes remain for the immutable H1 maturity window.
CHEAT_SIMULATION=1 KEEP=1 TARGET=https://tcp.1pc.tf npm run cheat
```

The full command remains the manual/pre-release and scheduled-lab drill. CI does not run
it on `tcp.1pc.tf`: a safe scheduled run must first provision its own disposable 100-team
stack and retained evidence namespace, and this repository workflow has no such isolated
host or credentials. The drill freezes the roster and evidence baseline before it mutates
the event. It selects
five participants with no prior actionable evidence, submits four
other-team dynamic flags, coordinates 40 rapid wrong submissions from one team across
five authenticated accounts, and visits three same-origin honeypot routes from a separate
zero-score clean team. Honeypot provenance uses `ORIGIN`, then the lifecycle-wide
`BROWSER_ORIGIN`, then `TARGET`, so a direct local listener can still declare its canonical
browser origin. Every
other frozen roster member is a clean control, including a team with
actionable evidence from ordinary play before the baseline. It waits for the durable
evaluator and background reconciler, then exercises concurrent read-only report requests.
It requires `StolenFlag`, `HighWrongRate`, and `AutomatedPattern` evidence, exact risk
scoring under the installation's configured rule weights, and three tagged raw honeypot
rows with authenticated user attribution but null competitive attribution. Honeypot hits
must create zero outbox jobs, suspicion events, or report score. The drill also
requires no actionable clean-team false
positive, no duplicate evidence, and no unexpected HTTP response. Direct request/outbox
signals must exist before any report read; background-only signals are awaited separately,
and the final report must reconcile to the independently scored ledger without mutating it.
HighWrongRate is intentionally pending during that immediate phase: after the raw/outbox
checks, the disposable orchestrator waits for the immutable 40-submission window to mature
and lets the normal reconciler emit H1. The runner fails rather than changing the game clock,
rewriting evidence timestamps, or weakening the detector's solve-suppression grace period.
Context-only network
correlations remain non-accusatory; shared addresses spanning more than four teams are
suppressed as event-NAT/campus noise.

For a 100-team integrated run, the result must name exactly five offenders and all 95
controls; a standalone run covers the exact non-offender complement of its frozen roster.
Each run baselines submissions, honeypot rows, and suspicion events before it creates any
drill fixture or starts k6. It
then requires exactly four actor-and-answer-matched stolen submissions, 40 distinct
actor-and-answer-matched wrong submissions, three tagged raw rows covering the three
expected baits, and new detector evidence bound only to the actionable submissions,
actors, challenge, and evidence keys. The five fixture-only bot accounts move to the selected brute-force team
and receive fresh security stamps, which creates fresh authenticated limiter partitions
without weakening the production rate policy. The fresh-actor selection and exact
post-baseline evidence checks prevent retained findings from making a broken rerun pass.
Standalone drills own the host orchestration lease; an integrated child validates and
inherits the lifecycle parent's lease token.

The runner prints direct admin links and adds only non-secret result metadata to
`.lifecycle-state.json`; the ignored mode-0600 lifecycle file itself remains sensitive
because provisioning stores flags and security stamps there. The temporary k6 JWT/flag
input is removed from `/tmp` immediately after k6 finishes. A retained namespace cannot
be torn down or reprovisioned accidentally. When
review is genuinely complete, deletion requires the explicit override:

```sh
DELETE_RETAINED_EVENT=1 npm run teardown
```

For a long event, distributed mode starts one constrained k6 container per team. Each
client gets a distinct Traefik-network source IP, downloads its own WireGuard
configuration, and attacks the other teams' real BYOC listeners over the VPN. Isolated
service mode gives every team a separate flag-service container instead of sharing one
fixture process:

```sh
TEAMS_JEO=20 TEAMS_AD=100 EVENT_DURATION_SECONDS=10800 npm run provision

TARGET=https://tcp.1pc.tf FLEET=100 VUS=100 DURATION=1h KEEP=1 \
  DISTRIBUTED_TEAM_CLIENTS=1 LIFECYCLE_ISOLATED_SERVICES=1 \
  REQUIRE_ISOLATED_SERVICES=1 TEAM_THINK_SECONDS=5 npm run lifecycle

npm run teardown
```

Run `observe.mjs` alongside a long lifecycle run to sample the public and local health
paths, core containers, full workload fleets, PostgreSQL, Redis, and the host. Its
metadata uses an explicit non-secret allowlist; JWTs, database passwords, WireGuard
keys, and capabilities are never serialized.

The 13 July 2026 one-hour run kept the public health path available for 360/360 attack-
window probes, but found event-critical round drift, an 11.1% VPN attack-path failure
rate during full reconciliation, nine scoreboard 500 responses, and a KotH epoch that
could not settle. Treat that run as a diagnostic baseline, not a passing capacity claim;
see [`REPORT.md`](REPORT.md) for the full evidence and prioritized remediation list.

Historical crown-cycle acceptance run (13 July 2026, `VUS=400 FLEET=4
DURATION=300s`) sustained approximately **9,555 requests/s** with **0 % unexpected
non-2xx responses** and **0 % server 5xx responses**. The health probe succeeded
493/493 times (p95 8 ms, max 41 ms). Endpoint p95 values were 308 ms for the
combined board poll, 252 ms for the A&D epoch board, 97 ms for Jeopardy details,
and 166 ms for A&D submit. The driver completed two crown cycles, confirmed one
acquisition, and accepted 45 KotH capture writes. Every duplicate, overlapping
cycle, stale-container, cross-cycle token, void-evidence, cooldown-window, holder,
runtime-operation, and rollup integrity check was zero after the run.

KotH provisioning builds a dependency-free competitive hill fixture whose
port-8080 response matches the functional checker. A paired immutable
`KOTH_CONTAINER_IMAGE`/`KOTH_CONTAINER_PORT` override can replace it. The first
bootstrap hill carries the same hashed `rsctf.managed` and `rsctf.scope`
installation identity as the isolated server; an unlabeled or foreign-scoped hill is
correctly rejected by runtime reconciliation. The first
official boundary snapshots the 12-tick epoch, 3-tick crown cycle,
1-tick champion cooldown, 2-tick claim confirmation, roster, hill image, and service
weight. The lifecycle worker then destroys that bootstrap hill and adopts one managed
replacement from the same image. Because round advancement waits for the checker pipeline,
the full lifecycle gate uses a conservative 300-second run: `DURATION>=120s` requires at
least one confirmed acquisition, `DURATION>=240s` also requires a completed crown cycle,
and `DURATION>=300s` requires the checker to reject a revoked prior-cycle token. Override
only for a deliberately shorter diagnostic run with `CROWN_MIN_ACQUISITIONS=0`,
`CROWN_MIN_COMPLETED=0`, or
`CROWN_MIN_STALE_REJECTIONS=0`.

Post-load integrity gates cover duplicate cycle rows, simultaneous active cycles,
duplicate acquisitions/control observations/scoped tokens, duplicate runtime operation
identities, cross-cycle token attribution, stale-container evidence, scorable platform
voids, malformed cooldown spans, and a holder projection that disagrees with the current
active cycle. The k6 player and admin KotH pollers separately fail on malformed
formula/cycle/confirmation, reset, provisional, cooldown, recovery, container-identity,
or receipt fields.

Setup notes: captcha (`AccountPolicy:UseCaptcha`) must be off in `Configs` for the live
onboarding cohort (a bot gate, not a load concern — the runner assumes it's disabled;
restore it after); register needs a 64-hex `fingerprint` (any well-formed one is
accepted). A&D/KotH accepted participations are DB-seeded (an API accept on a self-hosted
game would spawn a container per team). `EPOCH_READY_TIMEOUT_SECONDS` controls the
automatic-boundary wait (default 360 seconds); a timeout reports the observed checker,
roster, round, and flag counts instead of starting k6 against partial state.

Historical findings (600 teams, 400 VUs, 120s, single node): **~1,270 req/s, 0 % server 5xx, 0 %
non-2xx**, every integrity check clean (0 duplicate rounds/attacks/KotH-tokens/
participations, 0 container leak, 0 panics), and healthz stayed at **p95 10 ms**
throughout. rsctf ~2.7 cores / 2 GB, Postgres ~2.5
cores / 296 MB — the RAM + the 20 s onboarding p95 are the **argon2 register flood**
(memory-hard by design, on `spawn_blocking`, so healthz never blocked). This run **found
a real bug** — a first-blood race (concurrent correct submits 500'd on `pk-FirstSolves`),
fixed with an `ON CONFLICT` claim.

## Error inbox

`npm run error-inbox` requires a fresh disposable release server on a loopback
`TARGET`, `PG_DATABASE=rsctf_error_inbox_load`, `PG_CONTAINER`, `RSCTF_CONTAINER`,
`RSCTF_METRICS_TOKEN` matching the server, and `RSCTF_ERROR_INBOX_LOAD_ACK=disposable`. The fixture must have no games or
existing error occurrences. Set `SUMMARY_JSON` to retain evidence.
For a native loopback development process, set `RSCTF_ERROR_INBOX_PID` instead
of sampling the application container. Process snapshots use cumulative CPU
percentage and resident KiB; container snapshots use Docker's CPU/memory values.

It runs two 30-second fixed-rate phases: 2 anonymous reports/second and 20 health
reads/second, first normally and then while the diagnostics writer lock is held.
Both phases require zero server errors or dropped iterations and p95 below
200ms. Post-run checks verify grouping/count integrity, dropped-report accounting, no writes while blocked,
and no event creation. Resource snapshots and complete k6 distributions are
saved beside the summary. This is a functional latency gate, not a before/after
performance improvement claim.
