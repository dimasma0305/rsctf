# Scale the single binary

rsctf remains one executable and one container image. `RSCTF_ROLE` only selects
which responsibilities a copy starts; it does not create a second application,
protocol, or repository.

Keep `RSCTF_ROLE=all` for the normal one-replica installation. Move to roles
only after the single process is healthy and measurements show that HTTP polling
or round execution needs more capacity.

## Scoreboard pages and timing metrics

The web scoreboard requests `/api/game/{id}/scoreboard/page` with `skip` and
`count` (default 30, maximum 100). Optional `divisionId`, `search` (128 UTF-8
bytes), and `locateTeam` select a page from the canonical cached standings.
The result retains the scoreboard metadata and adds `total`, `skip`, `count`,
`located`, and `snapshotVersion`. Ranks, dynamic decay, blood bonuses, timelines,
and the public freeze come from the same scoring implementation as the retained
full-board API. Each response is a complete snapshot; navigating pages reads the
current generation rather than retaining an obsolete event snapshot indefinitely.
The existing full-board wire size bound still applies to the canonical snapshot.

Pages use private conditional HTTP responses. Their validators include the
query and visibility scope; unchanged reads reuse the parsed SWR value. Search
and page misses coalesce, serialized pages use the existing bounded tiered cache,
and Moka coalesces snapshot decoding with a 32 MiB conservative weight budget.
There is no per-team or per-query permanent database projection.
Live page reads use the same global request budget as the legacy full-board
route; they do not consume the heavy-query bucket during push refreshes.
An open team-details dialog retains the last observed row if the team moves
off the page. Closing it, changing games, or changing viewers clears selection.

`GET /api/game/{id}/scoreboard/ctftime` emits
`{"standings":[{"pos":1,"team":"Example","score":100}]}`. It always uses the
public freeze-aware standings, including for authenticated organizers. It rejects
hidden/unlisted and pre-start events and preserves the event VPN gate. Only
overall-ranked teams appear. The ordinary scoreboard and page continue to support
direct links to unlisted events under the established visibility contract.
This feed supports Jeopardy-only events; A&D/KotH or mixed-format games return a
clear unsupported-format error instead of exporting incomplete Jeopardy totals.

The admin-only `/api/admin/realtime/metrics` response includes `performance`:
ordinary tiered-cache L1/L2 hits and misses, cache read duration, scoreboard rebuild
duration, checker scheduling delay and execution duration, and started/completed/
timeout/no-runway counts. Metrics are cumulative per process and reset on restart.
Histogram `counts` are non-cumulative buckets with microsecond upper bounds; the
last bucket includes all larger durations. Counts and durations are independent,
best-effort atomic observations. They retain no game/team IDs, cache keys, or flags.
The cache counters describe ordinary `TieredCache::get` calls, not authoritative
credential operations or a deployment configured without Redis.

`RSCTF_SCOREBOARD_BACKGROUND_REFRESH=true` enables optional read-ahead. HTTP roles
refresh at most 64 recently viewed public/monitor variants, with two concurrent
refreshes per process and a two-second work budget. A three-second shared cache
lease coalesces replicas. Idle views expire after 30 seconds; ended views stop after
a final refresh. Publication uses an authoritative compare-and-set so invalidation
or a newer writer wins. The existing hard cache TTL and on-demand miss path remain
in force. The default is `false`: read-ahead trades additional scoring work for
lower cache-miss latency and should be enabled only after measuring that tradeoff.

Running-instance pools are not enabled by these options. They require separate
admission budgets and safe per-team secret assignment and consume idle RAM/disk;
image pre-pull and smoke-start preflight remain the default startup preparation.

### Reopening a shared challenge

Apply migration `m0410_shared_open_receipts` before upgrading the web replicas.
The first open after upgrade or after five seconds without a verified owner
checks the backend and refreshes its lease. Reopening preserves any longer
extension. Within that window eligible players reuse the publication under
shared locks. Each new operation gets a durable receipt. An exact retry
uses the original receipt without extending the observation window.

Launch admission, replacement and teardown remain coordinated across
replicas. While a reaper or configuration writer has exclusive access, the
client may receive a retry delay. Retry the same operation ID. Measure with
the [shared instance load check](https://github.com/dimasma0305/rsctf/blob/main/tests/load/README.md#shared-instance-reopen-and-retry)
after all web replicas have upgraded.

### Team profile and membership changes

Apply migration `m0411_team_removal_leases` with the other forward migrations.
Drain membership changes and BYOC setup downloads during a mixed-version
upgrade. Resume both after every replica serving these requests has upgraded.
Older replicas do not check the new lease.

Admin and captain profile edits share one revision counter. A change commits
its scoreboard invalidation in the same transaction. A stale captain edit
requires a reload. Repeating an unchanged admin edit keeps the same revision.

When someone leaves or a captain removes a member, RSCTF rotates the invite
and pauses new BYOC setup downloads for that team while it revokes the old
peer and disconnects tunnels. It releases the roster transaction during this
wait. Before removing the member it checks the lease, account, captaincy,
membership, event registrations and scoring rules again. API keys, SSH keys
and KoTH access are revoked with the membership change.

A failure leaves the member on the roster. The team may still need a fresh
invitation or BYOC bundle. Check network-owner health and retry the change.
The external wait is capped at 60 seconds. An interrupted request can hold
BYOC downloads for up to 90 seconds from lease acquisition. Expired owners
cannot finish a removal. No manual database cleanup is required.

### Challenge preview teardown

Drain administrator preview changes, challenge topology changes and deletions
during a rolling upgrade. Resume after all writers honor preview teardown
claims. Deletion and topology changes hand preview shutdown to the managed
container reaper before taking the final game lock. If a preview was created
during that interval or cleanup is still pending, the operation returns a
retryable error. Wait for the indicated delay, reload the preview and retry.
Repeated failures warrant checking runtime and capture health. Leave the
container record and cleanup claim in place for recovery.

### Challenge review and repository removal

After gaining game control, organizer writes recheck the current role and
security stamp. For a manager the transaction also locks the game assignment
until commit. A removed organizer must regain access before retrying. After
releasing control for a build, the reviewer must pass these checks again.

The game writer uses the runtime transition's existing database session for
review, topology and challenge deletion transactions. Checker publication
uses a nonblocking lock in that transaction. A busy publication or game
writer returns a temporary error. Wait for the retry interval and reload
the challenge before approving it again.

An immediate build commits the pending definition first. Approval checks
the organizer's current authority, the scoring lock, the reviewed definition
and the published digest again after the build. A failed or superseded build
leaves the challenge pending. Repository removal checks for missing
definitions, disables eligible challenges and clears hill ownership on the
same game transaction. A conflicting definition edit rolls back the batch.

The runtime session stays reserved during a build or container teardown.
Allow additional pool capacity for those operations and normal event reads.
The single-connection regression covers the protected SQL and attachment
review path only. It does not establish a production pool size.

## Supported roles

![Choose all, web with control, or web and engine with a single network owner. The role matrix below lists the responsibilities.](/diagrams/rsctf-architecture.svg)

[Open the role diagram](/diagrams/rsctf-architecture.svg) ·
[View the Mermaid architecture source](https://github.com/dimasma0305/rsctf/blob/main/docs/public/diagrams/rsctf-architecture.mmd)

Each column is a separate deployment choice. `N` means one or more replicas.
Only the [socket-free web](#socket-free-web) overlay moves the named Docker
lifecycle requests from web to control. In direct mode web still handles
these requests. Keep the network owner reachable for the player proxy,
interactive sessions and trusted agent connections in either mode.
The [isolated proxy link pilot](#isolated-docker-proxy-links) requires a
single owner for Docker placement and player proxy connections. Use
`all` or a `control` process that owns runtime routing. Keep event VPN off
for that installation.

| Role | Replicas | Responsibilities |
| --- | ---: | --- |
| `all` | Exactly 1 | API, React client, hubs, maintenance, all A&D/KotH rounds, VPN/BYOC/SSH, packet capture, migrations and optional Docker proxy links |
| `web` | 1 or more | Public API, React client, hubs and direct-mode runtime handlers. Excludes lifecycle handlers in control routing mode |
| `control` | Exactly 1 | Stateful BYOC/container-exec API, optional lifecycle handlers and Docker proxy links, maintenance, all round processing, VPN/BYOC/SSH, session authorization and packet capture |
| `engine` | 1 or more | Health and metrics, durable jobs, maintenance and rounds for games without BYOC or trusted-worker A&D services |
| `network` | Exactly 1 | Stateful BYOC/container-exec API, VPN/BYOC/SSH, session authorization, packet capture and rounds for games with BYOC or trusted-worker A&D services |
| `migrate` | One-shot | Apply PostgreSQL migrations and exit |
| `development` | Local only | API preview, migrations and durable jobs. No production round engine or network owner |

`control` is the simple split companion for `web`. The advanced topology replaces
it with `engine` plus `network`; never run `control` alongside those roles.
PostgreSQL locks, unique constraints, and durable round leases allow engine
workers to be active-active. The network role remains singleton because
WireGuard, firewall rules, SSH listeners, and live yamux tunnels are process-local.

The composition-root worker registry (`src/runtime_workers.rs`) assigns challenge
imports, revision effects, repository pushes/scans, mutation retention, mail
delivery, native ZIP patch builds and control jobs to `all`, `control`, `engine`, and `development`.
Neither `web` nor `network` consumes those queues. PostgreSQL claims coordinate
multiple eligible engine replicas; process-local wakeups are hints, backed by
polling. The advanced topology therefore has consumers for the same durable
work as the simple split deployment.

Control job limits apply across the deployment.

| Queue | Concurrent jobs | Work |
| --- | ---: | --- |
| Gameplay | 2 | Reset, rollback, activation and A&D reconciliation |
| Build | 2 | Challenge build, batch build, workload rollout and image preflight |
| Maintenance | 1 | Competition resume, variant generation and security derivation |

Within each queue, games with fewer running jobs take priority. The oldest
eligible job breaks ties. Adding engine replicas does not raise these limits.
Compare per-game completion times with both build slots occupied before tuning
capacity. The disposable benchmark is documented under **Control job fairness**
in `tests/load/README.md`. Supervised workers stop claiming on shutdown.
An unstarted claim can be returned immediately. An interrupted external operation
retains its lease until the existing 15-minute crash-recovery window expires.

A hosted A&D reset, rollback or activation retains its operation ID across
executor recovery. A replacement may already exist while its endpoint is
withdrawn. Publication checks the current job lease, service, round, image
and backend together. An expired executor cannot finish that job or publish
its endpoint. Let the next owner resume the operation. Do not remove the
candidate manually. Drain earlier executors before relying on this behavior.

For trusted worker rollouts, each workload generation, resource reservation
and proxy handle commit together under the job lease. A reclaim can republish
a matching handle left one generation behind by an older executor. It cannot
skip generations or overwrite a replaced handle. Both changed and unchanged
definitions wait for the assigned generation on a live worker session before
they count as ready. Inspect the per-workload outcome counts on the receipt.
Use the [native worker restart drill](https://github.com/dimasma0305/rsctf/blob/main/tests/load/README.md#native-worker-restart)
to measure readiness, reconnection and lease recovery separately.

Ended A&D/KotH workloads have a separate cleanup supervisor. A pass claims at most
16 individual rows and has a 270-second budget, with a 240-second per-item budget.
Failed items back off independently, up to 15 minutes. A timed-out item's
10-minute lease is retained because an external operation may still be finishing.
Final snapshots and capture teardown fences remain prerequisites for destruction;
backend identities survive failures. This worker does not block the maintenance
chain's accepted-participation recovery.

See [monitoring](monitoring.md) for authenticated metrics on every serving role.

Scheduler ownership applies to the whole game. In the advanced layout, an
enabled, approved A&D challenge makes the game the network role's responsibility
if it is self-hosted or has a team service with a trusted-worker backend.
The rule includes the game's other A&D services and KotH hills. A worker
profile alone does not establish placement. An engine can prepare the game
before the first worker-backed service appears. The round transaction checks
ownership again when placement changes. See the
[event handover procedure](operations.md#hand-over-a-temporary-event-web-process).

```text
small                         split                       advanced

all x1             web xN ─────────────┐        web xN ─────────────┐
                       control x1 ──────┼─ PostgreSQL     engine xN ─┼─ PostgreSQL
                                      ├─ Redis          network x1 ─┼─ Redis
                                      └─ shared files               └─ shared files
```

## Cluster invariants

Every long-running split role must share:

- one exact, reviewed rsctf image build; never deploy split roles from `latest`;
- one authoritative PostgreSQL database;
- one Redis service for L2 cache, realtime fanout, maintenance election, and
  distributed API rate limits;
- the same JWT secret and public URL;
- one storage namespace and configuration;
- one routing mode and one challenge namespace. Runtime owners must use
  the same backend and daemon view. With [control routing](#socket-free-web)
  web uses the `none` backend and only control has daemon access.

Treat those resources as one installation boundary. Independent rsctf
installations must not share a Redis logical database or Kubernetes
control/challenge namespace pair: cache keys, channels, and namespace resources
can collide. They may share one Docker daemon only when each installation has a
different `RSCTF_DOCKER_SCOPE`, A&D network name, and non-overlapping A&D CIDRs.
The scope is shared by replicas and prevents orphan cleanup or crash recovery
from adopting or deleting another installation's challenge containers.

Redis Pub/Sub events are best-effort UI notifications. A Redis interruption can
drop a live notification, but it cannot change scores or round correctness;
clients recover through their normal polling reads. A split role reports not
ready while configured Redis is unavailable.

Each binary derives a build/protocol fingerprint from its Rust source,
dependency lockfile, and the runtime-role coordination protocol. Heartbeats only
satisfy another role's readiness when that fingerprint matches. This turns an
accidental mixed-image rollout into an explicit `runtime role build mismatch`
instead of a healthy-looking, partially compatible topology.

Live A&D packet capture is also singleton-owned. Every `all`, `control`, or
`network` process is eligible, but a PostgreSQL session lock selects one owner.
The owner rebuilds its process-local libpcap threads from `AdTeamServices` after
restart. Mutations advance a durable generation, and teardown waits for that
generation to be acknowledged after obsolete threads are joined; this prevents
an old IP/port filter from observing a replacement container. Collection is
Docker-only today and requires `CAP_NET_RAW` plus visibility of the selected
`RSCTF_CAPTURE_DEVICE`; all roles still need the shared files mount to serve the
resulting pcaps.

Local `RSCTF_STORAGE_ROOT` contains more than downloadable blobs: repository
worktrees, checker files, packet captures, and snapshots also use it. Docker
replicas on one host share the same `files_data` named volume because every role
manifest mounts it. Kubernetes or multi-host
deployments need an RWX filesystem. `RSCTF_STORAGE_BACKEND=s3` moves
content-addressed blobs to S3, but does not remove the shared-filesystem
requirement for those working paths.
Split binaries also require `RSCTF_SHARED_STORAGE=true` as an explicit operator
acknowledgement. This is a fail-fast guard against accidentally starting a
healthy-looking replica on node-local disk; it does not replace verifying the
RWX mount itself.

The RWX filesystem must preserve atomic same-directory rename and POSIX
advisory file locks (`flock`) across clients. Checker revisions are published by
rename and held under a shared execution lock while maintenance takes an
exclusive lock for deletion. A volume that only shares bytes, but not those
semantics, is not safe for split roles.

Changing an existing installation from local blobs to S3 does not copy old
objects and there is no dual-read fallback. Copy every hash from the local
sharded store to the matching S3 key prefix before changing the backend, verify
the object count, and keep the local backup through the rollback window. Startup
and `/healthz` verify access to the selected backend using a small
`.rsctf-health` object; that proves credentials and reachability, not that a
manual historical copy was complete.

File-based blob publication is limited to two concurrent uploads per process and
512 MiB per file. It hashes and verifies the source twice before new publication;
local copies use 128 KiB buffers, and S3 uploads send one 8 MiB multipart chunk
at a time through `object_store`. A complete existing hash reuses that stored
snapshot after the first hash pass, avoiding another read and write.
Callers must keep their durable reference fence until
publication commits; uploading a file alone does not create a database reference.

Local file uploads stage under `<blob-root>/.uploads` on the **same filesystem**
as the sharded blobs. Maintenance scans at most 256 entries per pass and removes
only upload UUIDs older than one hour whose cross-process file lock is free.
S3 operators must configure an `AbortIncompleteMultipartUpload` bucket lifecycle
rule (for example, after one day) for the configured blob prefix. Normal errors
and cancellation attempt an abort, but a terminated process or a lost initiate
reply cannot guarantee it. Do not apply object-expiration rules to referenced
blobs. RSCTF retention checks references before deleting content.

Large static challenge downloads can bypass application bandwidth only when
the operator explicitly sets `RSCTF_ASSET_SIGNED_URL_TTL_SECS=30..3600` with
the S3 backend. Authorization and audit remain in RSCTF; the returned S3 URL is
short-lived and limited to one immutable object. Leave the setting at `0` for
local storage. Team-generated attachments and writeups are never redirected.
When placing a CDN in front of S3, require signature validation before cache
lookup and keep the origin bucket private; never strip or ignore signed query
parameters at an unauthenticated edge. Objects default to `private, no-store`;
shared edge caching requires an explicit provider-specific override after that
signature gate and must not outlive the signed authorization window.

### Immutable repository sources

For new trusted imports outside the live scoring window, RSCTF prepares a
process checker from the exact staged source object. A registry-only challenge
that needs no full build archive retains just the checker tree, including its
dependency pins. This leaves registry pulls unchanged. PostgreSQL publishes
the checker revision path and archive reference together, comparing both
previous values. A failed publication keeps the old pair. Existing imports
have no automatic backfill. Preserve their working files and use a normal
approved import outside scoring to refresh them.

Internal builds and checker preparation share verified source bytes per
process. Allow up to 80 MiB of retained payload across eight entries, plus
active readers and two concurrent fills of up to 72 MiB each. A cold read
checks the content hash. Reuse lasts at most 120 seconds from insertion.
Every hit verifies the stored size and fails closed on missing or truncated
objects. A same-size substitution cannot supply new bytes through a warm
entry. The next cold read detects corruption. Live patch policy comparison and
new checker publication always reread the body. Reads time out after 45 seconds.
Private source downloads still authorize and stream directly. Prepared Python
environments and their execution locks remain on shared working storage.

### Closed capture storage

Leave `RSCTF_CAPTURE_PUBLISH_CLOSED=false` through migration
`m0413_capture_objects` and until **all** processes run the upgraded binary.
Older inventory rebuilds discard object references. Coordinate any downgrade
before enabling publication. Back up PostgreSQL, working files and all referenced
objects together. Never run an older reconciler against a published inventory.

Enable this only on a private S3-compatible installation approved to store
capture data. Set `RSCTF_CAPTURE_PUBLISH_CLOSED=true` on capture owners
(`trafficCapture.publishClosed` in Helm). Keep identical storage configuration
on readers and maintenance. This does not enable packet collection. A local
backend retains only the existing working files. Disabling the setting stops
new publication. Existing references still support recovery and retention.

- Only explicit writer closes of files up to 512 MiB qualify. Set the capture
  file limit accordingly. Legacy, open, oversized and interrupted files without
  a recorded close stay on disk. A full writer queue or a failed close write
  can leave a working-only copy. Scans cannot infer that a writer has stopped.
- Each eligible process takes one three-minute lease at a time and limits
  publication to two minutes. The blob store has an additional 45-second
  transfer timeout. A lost lease leaves the working file eligible for retry
  until rotation or deletion. New uploads share normal blob admission.
- Keep the shared filesystem. Closed files remain as a bounded working copy
  until rotation. The monitor's existing download, archive and inspection routes
  can recover a missing copy. They never redirect to the bucket. A cold read
  checks length and SHA-256, then rechecks ownership before creating a hard link.
  The capture tree must support hard links within one filesystem and advisory
  locks. Allow two concurrent fills per process with a 120-second transfer
  deadline. A recovery respects the free-space floor and participation budget.
  It cannot evict a different file. Warm reads use the local copy.
- Explicit deletion, rotation and game expiry release inventory references.
  Maintenance reclaims unreferenced blobs and abandoned temporary files.
  A versioned bucket may retain older versions and delete markers. Set their
  retention to meet your privacy and disaster recovery requirements.

On a disposable installation, check aggregate counts before and after a
rotation, a simulated interruption and a restore. Investigate pending rows
that persist across multiple lease periods. Keep filenames and hashes private.

```sql
SELECT count(*) FILTER (WHERE closed_id IS NULL) AS working_only,
       count(*) FILTER (WHERE closed_id IS NOT NULL AND local_file_id IS NULL) AS pending,
       count(local_file_id) AS published,
       coalesce(sum(size_bytes) FILTER (WHERE local_file_id IS NOT NULL), 0) AS published_bytes
FROM "TrafficCaptureFiles";
```

## Keeping browser tabs working during updates

Every web or all-in-one replica publishes its flat, hashed Vite files under
`$RSCTF_STORAGE_ROOT/.rsctf-frontend-v1` before accepting traffic. HTML stays
local to each image. During a rolling update both versions serve each other's
chunks. Once all replicas switch, new page loads get the new HTML. Keep
`/static/` routed to the web service. Preserve its one-year immutable cache
headers and avoid caching HTML or asset misses at the proxy.

All web replicas need the **same persistent writable filesystem**, even with an
S3 blob store. Use the shared Compose data volume or one Helm ReadWriteMany
claim with atomic directory rename and working cross-node advisory file locks.
Restrict write access to trusted RSCTF processes. Keep the following settings
identical across replicas.

| Compose variable | Helm value | Default | Range |
| --- | --- | ---: | ---: |
| `RSCTF_ASSET_GRACE_SECONDS` | `frontendAssets.graceSeconds` | 86400 | 60–2592000 |
| `RSCTF_ASSET_RELEASES` | `frontendAssets.releases` | 3 | 2–12 |
| `RSCTF_ASSET_BUDGET_MIB` | `frontendAssets.budgetMiB` | 256 | 1–4096 |

Allow room for all releases deployed during the grace period plus the next
release and filesystem overhead. Each release counts in full, including shared
files. The collector checks at startup and each minute. Grace starts when it
first observes the last replica of a release has exited. The oldest inactive
release can expire sooner under count or byte pressure. Active releases are
pinned. Startup fails if live releases and the incoming release cannot fit or
if a hash name conflicts. Check the limits, storage permissions and available
space before retrying. Never delete files manually from an active cache.

### First upgrade from a release without retention

Older replicas cannot read the shared cache. For the first update, prepare the
new pool and switch traffic together. Extract the previous trusted immutable
image's static directory into an empty, private directory before the update.

```sh
seed_dir=$(mktemp -d)
seed_id=$(docker create --entrypoint /bin/true "$PREVIOUS_IMAGE")
docker cp "$seed_id:/app/web/build/static/." "$seed_dir/"
docker rm "$seed_id"
```

Make only these public assets readable by the web process. In a Compose override
mount that directory read-only at `/previous-static` in the web service and set
`RSCTF_PREVIOUS_STATIC_DIR=/previous-static`. For Helm, copy the files into a
dedicated directory on the shared claim and set the absolute path through
`extraEnv` on the web release. Verify a previous hashed URL on every new replica.
Remove the seed setting and temporary copy after cutover. Without a seed, a
pre-upgrade tab may need a manual refresh after saving work. Subsequent rolling
updates need no seed.

## Container backend constraint

The default, `RSCTF_RUNTIME_ROUTING=direct`, serves synchronous container
operations on API replicas. Each role that serves those endpoints must reach
the same backend. For split Docker an opt-in [socket-free web](#socket-free-web)
configuration moves these handlers to control.

- On one Docker host, replicas may share the same Docker socket.
- A remote `DOCKER_HOST` may be shared if it is secured and all containers are
  created by that one daemon.
- Every replica in one installation uses the same `RSCTF_DOCKER_SCOPE`. Give
  independent installations distinct scopes; the default derives from their
  JWT secrets, while an explicit value survives secret rotation.
- Independent node-local Docker daemons are unsupported because persisted
  container IDs do not currently carry daemon ownership.
- Kubernetes is naturally shared through its API and is the preferred backend
  for managed challenge replicas when application replicas span nodes.
- The in-process BYOC yamux relay is not yet supported by the Kubernetes
  backend.

Persisted challenge build archives are a narrower Docker-only seam: the build
uses a tag as a staging name, then records and provisions only Docker's immutable
image ID. A split role therefore refuses to run an archive build unless the
resolved backend is Docker and
`RSCTF_SHARED_DOCKER_DAEMON=true`. Set that acknowledgement only on the roles
that build and run containers and only when they address the same daemon.
Kubernetes and independent Docker
daemons must use images built and pushed outside rsctf. A mutable registry tag
can be resolved to a repository digest only when the build role can reach Docker;
otherwise configure `registry/name@sha256:...` directly. Runtime Pods and
containers always receive the persisted digest, never the mutable source tag.
The Admin build-registry settings do not currently push inline archive builds,
so they do not relax this guard. Upgrades queue legacy container rows that lack
a digest; rebuild them before provisioning. Definitions already written as a
repository digest are adopted without rewriting that identity. Complete this
upgrade and rebuild pass before official KotH scoring starts, because its hill
image snapshot is intentionally immutable for the event.

### Socket-free web

This opt-in topology targets a single Docker host, one `control`, one or more
`web` replicas, and the bundled Caddy ingress. Keep direct routing until the
new mode has passed your isolated lifecycle and capacity checks. It excludes
A&D VPN, hybrid workers, named runtime profiles and engine/network splits.
Use Docker Compose 2.24.4 or newer. The last overlay replaces inherited web
mounts and network attachments. Preserve this order in the deployment directory.

```dotenv
COMPOSE_FILE=compose.yml:compose.roles.yml:compose.docker.yml:compose.roles.docker.yml:compose.caddy.yml:compose.roles.runtime.yml
```

Before start, inspect the rendered services privately. Web should have only
the shared files volume, the application and database networks, no exposed
host ports or added capabilities, `RSCTF_CONTAINER_BACKEND=none`, no Docker
socket and no `DOCKER_HOST`. Web startup rejects a socket at either standard
path. Control alone gets the daemon socket, the challenge proxy bridge and the
shared daemon acknowledgement. Keep the firewall sidecar. A Docker socket
confers host-level authority. Restrict direct connections to control and keep
the proxy trust range limited to the ingress network.

The [Caddy matchers](https://github.com/dimasma0305/rsctf/blob/main/deploy/Caddyfile) send the original request directly
to the [owner router](https://github.com/dimasma0305/rsctf/blob/main/src/server.rs). They cover player and exercise
containers, A&D reset, rollback, candidate verification and snapshots, runtime
administration, and deletion paths that tear down workloads. Authentication,
CSRF, Event VPN checks, rate limits, receipts and capacity admission still run
on the owner. No service identity or forwarded administrator authority is
issued. Wrong-tier requests fail closed. Control refuses lifecycle requests
during startup, capture restoration or loss of its singleton lease. Web
readiness requires the same source build and routing mode on control.

Keep the public URLs and operation headers unchanged. After a lost reply retry
the same request with its original operation ID and expected instance ID.
A completed create or extension replayed after retirement returns 409 while
its receipt is retained (24 hours). Refresh and issue a new action if needed.
Ordinary failed starts remain retryable. Never configure an ingress to replay
mutations automatically.

Recreate the edge, control and web together when changing modes. With a
disposable event, compare direct and routed operation latency at identical
arrival rates and capacity. Interrupt control between runtime creation and
receipt publication, then after commit before returning the response. Check
one runtime, one reservation, the same receipt and a clean teardown. Include
A&D reset and rollback across lease recovery. Inspect both web replicas for
unexpected access and confirm stale operations fail after replacement. Return
to the previous overlays together if verification fails.

### Host-port publishing cost

Open Docker challenges normally publish one random host port. With Docker's
userland proxy enabled, each published port also uses a helper process. Measure
daemon CPU, connection tracking and port pressure before changing host policy.
Setting `"userland-proxy": false` in `/etc/docker/daemon.json` applies to the
whole daemon and requires a planned restart. Private bind protection is still
required for kernel NAT.
Do not share one bridge across mutually untrusted challenges to save networks.

### Isolated Docker proxy links

For a disposable pilot, append `deploy/compose.proxy-links.yml` after the
base and Docker files on the combined role. Use a local Linux Docker 28+
daemon and Compose with `interface_name` support. Reserve the two unused
private /29 subnets shown in the overlay or change both subnets and both
owner addresses together. Keep the same Compose project name on restart.
The existing private bind and host firewall remain required for Open services.

- Each network has one owner interface (`rspx0`, `rspx1`, in list order)
  at subnet offset 2 and one Jeopardy workload at offset 3. Both bridges
  are internal, IPv4-only, labelled `rsctf.proxy-link=v1` and use Docker's
  isolated gateway mode. There is no host bridge address. Never add peers.
- The entrypoint drops inbound connections and forwarded packets on these
  interfaces inside the owner's private namespace. It admits established
  replies to owner connections. Startup checks these rules, each interface
  address and MAC, IPv6 disablement, owner identity and existing membership.
  Launch checks the firewall again. Treat firewall drift as an incident.
- Use Jeopardy, PlatformProxy, Isolated networking, no egress or callbacks,
  and a volume-free image. The link controls network placement only. The
  container keeps the image's configured user, Docker's default capabilities
  and a writable layer that disappears on replacement. The link does not
  set `no-new-privileges` or mount a separate tmpfs at `/tmp`.
- A stable operation ID is required. A busy pool returns temporary unavailability.
  A retained CREATED instance reserves its slot for the same operation.
  Disabled or incompatible links never cause an isolated workload to publish.
- RSCTF reserves the container labels `rsctf.proxy-link.id`,
  `rsctf.proxy-link.port` and `rsctf.proxy-link.deployment`. Images that
  define any of them are rejected.
- At creation, RSCTF computes a fingerprint from the immutable image reference,
  local image ID, configured user, root filesystem mode, launch settings,
  operation ID, link and port. When the proxy owner restarts or reuses a
  container, it checks the deployment and network. It rejects writable
  containers without a matching fingerprint.
- Private identifiers in `Containers.ip` start with `@rsctf-link-`. After
  normal proxy authorization the owner checks the deployment, container,
  port, bridge and endpoint generation before and after opening the TCP
  connection. Only then can the stream carry player traffic. The public
  entry stays a proxy UUID.

The pilot excludes event VPN, runtime profiles, remote daemons and worker
placement. A custom split configuration must place links and the namespace
guard exclusively on the singleton control role using control routing.
Never add the combined example to a split web service. The pool accepts
1–64 named links. Count each as a dedicated network and allow for the extra
Docker inspections on connect. Keep the default until the
[fixed-rate comparison](https://github.com/dimasma0305/rsctf/blob/main/tests/load/README.md#docker-proxy-comparison)
and authenticated proxy checks pass. Drain active and retained workloads
before adding or removing the overlay or changing names, addresses or order.
Retries reject a change in placement or link identity. Keep the original
network until each in-flight operation finishes or its owner retires it.
No database migration is needed.

## Migration ownership

The `all` role can migrate an empty or already-quiesced installation at startup;
that is not authorization for an overlapping upgrade. Split roles never
migrate. Migrations 0089–0091, 0395 and 0407 require an exclusive
[maintenance cutover](./operations.md#update-docker-compose).
Drain and stop the old application, take the database and file backup, run one
`migrate` process from the pinned new digest, and require it to succeed before
starting any new long-running role. Do not run these migrations underneath the
old binary. The migrator also checks PostgreSQL activity, but that point-in-time
check cannot prevent an old supervisor from reconnecting, so the deployment
drain is mandatory.

Use the same rule for a later release that changes migrations or the role
protocol unless that release explicitly documents mixed-build compatibility.
Drain interactive database sessions, PgBouncer, monitoring, and other logged-in
clients too: the migration preflight intentionally refuses any other session in
the same database. Never restore an old image after migration succeeds; restore
the pre-cutover database and files together if a rollback is unavoidable.
The heartbeat fingerprint deliberately keeps incompatible required roles out of
readiness. Once every role is already on one schema, protocol, and pinned build,
ordinary scale up/down of `web` and `engine` replicas remains online.

## Docker Compose: web plus control

The optional `compose.roles.yml` changes the base `rsctf` service into `web` and
adds one `rsctf-control`. It uses Compose's `!reset` tag to remove the base
service's fixed host port, so it requires Docker Compose v2.24 or newer and a
Caddy/other load balancer on the Compose network. On a fresh database with no
old runtime, start dependencies, migrate, and then scale the web service:

```bash
cd deploy
export RSCTF_IMAGE=ghcr.io/dimasma0305/rsctf@sha256:<release-digest>
export COMPOSE_FILE=compose.yml:compose.roles.yml
docker compose up -d db redis
docker compose run --rm --no-deps \
  -e RSCTF_ROLE=migrate -e RSCTF_MIGRATE=1 rsctf
docker compose up -d --scale rsctf=2
```

For every upgrade, set `RSCTF_IMAGE` to the new immutable digest in `.env` and
use the cutover command instead of the three manual commands above:

```bash
export RSCTF_IMAGE=ghcr.io/dimasma0305/rsctf@sha256:<verified-release-digest>
../scripts/compose-maintenance-cutover.sh \
  --project-name "${COMPOSE_PROJECT_NAME:-rsctf}" \
  --project-directory "$PWD" \
  --env-file .env \
  --image "$RSCTF_IMAGE"
```

It records the current two-web/one-control counts in a protected local state
file, stops regular and stray project runtimes, verifies none are running,
migrates, removes every stopped old runtime, and force-recreates only the new
digest. Migration failure leaves the stopped containers and state file in place
for a safe retry of the same command; it never runs `up` on failure.

That two-web default budgets `2×27 + 38 = 92` application connections against
the bundled PostgreSQL limit of 100. It preserves a small stop-the-world
migration and administration reserve, but it does not leave room for a surge
web replica: `3×27 + 38 = 119`. Review and increase PostgreSQL's connection
budget before adding that replica. Session-mode PgBouncer alone does not reduce
the number of simultaneously active application sessions.

For a shared Docker challenge backend, include both overrides so web API replicas
and the control owner reach the same daemon:

```dotenv
COMPOSE_FILE=compose.yml:compose.roles.yml:compose.docker.yml:compose.roles.docker.yml
```

For Docker A&D with WireGuard, use:

```dotenv
COMPOSE_FILE=compose.yml:compose.roles.yml:compose.docker.yml:compose.roles.ad-vpn.yml:compose.caddy.yml
```

The role-aware A&D override grants TUN only to control. Control already has the
narrow checker capability set and also uses `NET_ADMIN` for WireGuard plus
`NET_RAW` for the iptables ipset matcher; web replicas receive no Linux
capabilities. The web replicas retain Docker access
because their API routes may create or destroy player containers.

Scale only the public web service. The five-web example requires a PostgreSQL
connection budget sized with the formula below. Any PgBouncer must preserve
sessions (`pool_mode=session`, `RSCTF_DB_POOL_MODE=session`):

```bash
docker compose up -d --scale rsctf=5
docker compose up -d --scale rsctf=2
```

Keep `rsctf-control=1`. Compose does not provide a useful multi-host control
plane; use Kubernetes when the replicas need to span machines.

## Route stateful connections to the network owner

Ordinary API, frontend, and hub traffic goes to the web pool. These paths must
go to `control` or `network`, because they consume process-local tunnel state:

```text
/api/stateful/Game/{gameId}/Ad/Byoc/Agent/...  # long-lived agent WebSocket
/api/stateful/Game/{gameId}/Ad/Byoc/Image/...  # image exported by the owner
/api/stateful/edit/games/{gameId}/ad/koth/{challengeId}/recover
                                               # checker/firewall-owned recovery
/hub/containerExec
/hub/containerExec/negotiate                  # platform Admin terminal hub
/hub/containerExec/games/{gameId}
/hub/containerExec/games/{gameId}/negotiate  # game-manager scoped terminal hub
```

The control/network HTTP listener serves only these stateful endpoints plus
health probes. The recovery endpoint is the sole edit mutation on that listener;
all other account, admin, edit, and ordinary game APIs are rejected there and
must enter through the web service. The historical
`/api/edit/games/{gameId}/ad/koth/{challengeId}/recover` URL remains compatible:
the bundled Caddy rule routes it directly to the owner, while a web replica
returns a method-preserving same-origin redirect to the fixed stateful prefix.
Clients behind a prefix-only Ingress must follow that HTTP 307 redirect while
preserving the POST body; clients that disable redirects must call the fixed
`/api/stateful/.../recover` path directly.
The bundled Caddy transport does not pool idle connections to this low-volume,
stateful upstream, preventing a recreated singleton's stale socket from turning
a non-retryable recovery POST into a proxy-generated 502.

Terminal admission is source-IP limited and bounded to 128 connections per
network-owner process, with at most four connections per authenticated user and
four sessions per connection. Game-manager membership is revalidated before
each invocation. An `Open` resolves the database-owned target through the
container backend to an installation-labelled canonical runtime ID; the target
ownership rows are not re-read for every keystroke. Normal deletion destroys
the backend before its ownership is released. Operators and custom lifecycle
integrations must likewise destroy an old backend rather than reassigning a
live runtime ID while a terminal is attached.

The historical `/api/Game/{gameId}/Ad/Byoc/{Agent,Image}/...` paths remain
available for previously downloaded bundles. The included Caddy configuration
routes both forms. New bundles use the fixed `/api/stateful` namespace so a
portable Kubernetes Prefix rule does not capture unrelated game APIs.

The included Compose files move the stable `rsctf-network` DNS alias from the
all-in-one process to `rsctf-control` when the role overlay is enabled. Caddy
resolves both that singleton alias and the web service dynamically, so recreated
or scaled containers do not leave stale addresses behind. The shipped Caddyfile
refreshes Docker's embedded DNS every second and bounds a retired-container dial
to 500 milliseconds, leaving enough of the three-second retry budget to select a
surviving replica. For another proxy,
use an equivalent regex/path rule, preserve WebSocket upgrades, refresh service
discovery during scale changes, and give agent connections a long idle timeout.

### Live session authorization

Apply `m0412_session_authorization` before upgrading the servers. Its triggers
publish permission changes in the same transaction as each write. Existing
BYOC disconnect hints still run. All replicas must use the same writable
PostgreSQL database. Keep triggers enabled on live writes and drain active
sessions before restoring data. Older binaries retain their polling intervals
until they exit.

Each process with an active player proxy, SSH shell or BYOC tunnel shares a
single reader. It samples 512 generation counters one second after each read
and returns changed buckets. It releases the connection between samples and
stops when the last session leaves. Each writing transaction uses one slot
and up to 32 numeric routing hints. If all slots are locked, PostgreSQL
rejects the writer with a serialization failure. Retry the full operation
under its normal replay rules.

Every new session still passes its normal admission checks. A change wakes
the affected sessions for fresh checks against PostgreSQL. Missed generations
or overflow trigger a full recheck. Game start, game end and VPN override
expiry also wake the relevant checks without a database write. Each process
allows 16 concurrent rechecks within the existing 64-query authorization
budget. A sample timeout of two seconds, an invalid feed or a sample age of
four seconds closes affected sessions. An individual check has three seconds
including queue time, capped by the remaining sample lifetime.

If users disconnect together, inspect PostgreSQL pool waits and the
`session authorization feed unavailable` warning. Restore database access
before reconnecting. This reader bounds idle permission checks. Traffic
accounting, source collection and other transport work have separate budgets.

## Helm: one release per role

The chart's `runtimeRole` selects one role per release. This keeps scaling and
rollbacks independent without building another image. A production split uses
external/shared PostgreSQL and Redis, a pre-created Secret, an externally owned
challenge namespace when using Kubernetes, and one explicitly named existing
RWX claim, even when blobs use S3. The shared Secret must contain the configured
`database-url`, `redis-url`, `jwt-secret`, `identity-hash-key`, and
`bootstrap-token` keys. Generate the identity key independently and keep it
stable across replicas, restarts, and JWT rotations. The bootstrap token is
consulted only while the shared user table is empty. The
chart rejects bundled PostgreSQL or Redis,
`image.tag=latest`, or generated Secrets for every long-running split role; a
Kubernetes split also rejects a release-owned challenge namespace. The normal `runtimeRole=all` development
defaults remain available.

Use `strategy.type: Recreate` for the singleton `all`, `control`, and `network`
roles. Their network lease is deliberately fail-fast, not a hot standby: during
a one-replica `RollingUpdate`, the replacement cannot become ready while the
old Pod holds the lease, and the old Pod is then never removed. Scalable `web`
and `engine` releases may use `RollingUpdate` when storage supports overlap.

For a fresh installation with no old runtime Pod, run the explicit migration
Job first and wait for ordinary Jobs as well as other resources:

```bash
export RSCTF_IMAGE_DIGEST=sha256:<verified-manifest-digest>
kubectl create namespace rsctf-challenges --dry-run=client -o yaml | kubectl apply -f -
helm upgrade --install rsctf-migrate ./charts/rsctf \
  --namespace rsctf-system --create-namespace \
  --set runtimeRole=migrate \
  --set replicaCount=1 \
  --set postgresql.enabled=false \
  --set redis.enabled=false \
  --set existingSecret.name=rsctf-shared \
  --set-string image.digest="$RSCTF_IMAGE_DIGEST" \
  --wait --wait-for-jobs
```

Do not run that Helm command directly during an upgrade. Use
`scripts/kubernetes-maintenance-cutover.sh` with every runtime release named;
it proves their desired/current replicas are zero and their Pods are gone
before the Job, then requires one successful Job at the exact digest before it
restores any replica. A failed migration remains at zero and is retryable from
Helm's stored replica values. Pause GitOps and disable HPAs before invoking it;
the script rejects both unlisted runtime releases and HPA-managed Deployments.

Install and wait for the singleton `control` release (or the `network` release
plus at least one `engine`) before exposing web traffic. The challenge namespace
must be pre-created outside every role release and every role must keep
`kubernetes.createChallengeNamespace: false`. This prevents uninstalling or
rolling back one role release from deleting all live challenge workloads.
A web release can then use values such as:

```yaml
runtimeRole: web
replicaCount: 3

image:
  tag: "1.2.3"

existingSecret:
  name: rsctf-shared
postgresql:
  enabled: false
redis:
  enabled: false

config:
  dbMaxConnections: 27

persistence:
  enabled: true
  existingClaim: rsctf-files-rwx
  accessModes: [ReadWriteMany]

ingress:
  enabled: true
  className: nginx
  annotations:
    nginx.ingress.kubernetes.io/proxy-read-timeout: "3600"
  statefulRoutes:
    enabled: true
    # The Service created by the singleton control/network release.
    serviceName: rsctf-control
    servicePort: 8080

containerBackend: kubernetes
trafficCapture:
  enabled: false
kubernetes:
  challengeNamespace: rsctf-challenges
  createChallengeNamespace: false
  adServiceCidr: 10.96.0.0/12
  networkPolicyEnforced: true

strategy:
  type: RollingUpdate
```

Install one `control` release for the simple topology, or install `engine` and
`network` releases for the advanced topology. Give every release the same
Secret, PVC, challenge namespace, image tag, and backend configuration. Set
`kubernetes.createChallengeNamespace: false` on every role; no role release owns
the namespace resource. At the default concurrency settings, use
`config.dbMaxConnections: 27` for each web replica and `16` for each engine.
Use `38` for VPN control so the managed KotH callback has 16 authentication
slots above its 22-connection base floor. A network-only owner has base floors
of 17 without VPN and 20 with it; add at least one connection, or add 16 when
that network Service is the managed KotH callback target (`33`/`36`).

When advanced Kubernetes roles enable managed KotH reporting, point both
`engine` and `web` at the private `network` Service. The `network` release
derives its own exact callback selector. Each `engine` release must copy that
Service's complete selector because its own Pods expose only health endpoints:

```yaml
# rsctf-network values
runtimeRole: network
config:
  kothReporterBaseUrl: http://rsctf-network.rsctf-system.svc:8080

# rsctf-engine values
runtimeRole: engine
config:
  kothReporterBaseUrl: http://rsctf-network.rsctf-system.svc:8080
kubernetes:
  kothReporterPodSelector: >-
    app.kubernetes.io/name=rsctf,app.kubernetes.io/instance=rsctf-network,app.kubernetes.io/component=network
```

The example assumes the rsctf roles run in `rsctf-system` and challenges run in
`rsctf-challenges`. Keep the `service.namespace.svc` origin: a bare Service name
is looked up in the challenge namespace and cannot reach the callback Service.
The generated challenge NetworkPolicy uses those three labels together in the
rsctf release namespace. Do not shorten it to the shared application name: that
would let compromised challenge code reach unrelated web or engine Pods.
DNS egress is limited to the exact resolver addresses derived from the rsctf
Pod's `/etc/resolv.conf`, plus the conventional CoreDNS backend selector for
post-DNAT enforcement. Set `kubernetes.dnsCidrs` to the resolver IPs used by
challenge Pods when using NodeLocal DNSCache or an out-of-cluster control plane.
The resolver set is also part of crash-recovery identity, so a changed DNS path
cannot adopt a policy created for the old path.

When the deployment uses the A&D VPN, set `vpn.enabled: true` on every role so
web/engine mutations participate in the durable network-policy acknowledgement.
The chart grants `/dev/net/tun`, forwarding sysctls, and the UDP Service only to
`all`, `control`, or `network`; that owner also receives `NET_RAW` for the
iptables ipset matcher. Scalable engine Pods receive `NET_ADMIN` only for
their process-checker firewall; web Pods receive the shared intent configuration
without kernel privileges.

For any Kubernetes backend, set the same real cluster Service CIDR in
`kubernetes.adServiceCidr` on every non-migration release, including `web`,
even when VPN is disabled. Provisioning builds A&D/KotH policy synchronously,
and checker owners use that CIDR as their target allowlist; startup rejects an
empty value instead of waiting for the first custom checker or container.

For Helm deployments using the Docker backend, `trafficCapture.enabled: true`
grants `NET_RAW` only to the singleton `all`/`control`/`network` owner. Set
`trafficCapture.device` to the interface that sees the A&D service network, or
disable capture explicitly when the event does not use it. Kubernetes-backed
live capture remains unsupported.

Capture ownership stays beside the network role because libpcap must observe
the interface that forwards player traffic; scalable engine replicas do not
receive `NET_RAW` or pretend they can capture another Pod's network namespace.
This does not make route safety depend on a healthy capture task. The owner
heartbeats a 12-second PostgreSQL lease and publishes an acknowledgement for
the exact service id, container id, host, port, and owner epoch only after
libpcap startup succeeds. VPN policy admits a capture-required endpoint only
when that exact acknowledgement belongs to the current non-draining lease.

The network owner refreshes a kernel `ipset` every three seconds. The set of
capture-required endpoints persists, while each live acknowledgement has a
15-second kernel timeout, measured from the command's application in the kernel.
When refreshes stop, the existing live member expires without another userspace
decision. Graceful shutdown marks the
owner draining and waits for the resulting network generation before stopping
capture threads or releasing ownership. A replacement starts with a new epoch,
fences stale acknowledgements, starts every desired capture, and only then
reopens the corresponding routes.

If that graceful fence fails, the replica drops readiness and first attempts a
database-independent empty-live-set fence. Capture threads remain running for
the remaining fixed safety window when either fence is uncertain: 16 seconds
when only kernel expiry is needed, or 28 seconds when the old 12-second owner
lease could still refresh a 15-second kernel member. The required worker then
exits and releases its advisory session so process supervision can replace it;
there is no unbounded drain state that can retain capture ownership.
Forced cancellation also aborts the detached heartbeat and signals every pcap
thread. The 28-second window covers the old 12-second lease plus its final
15-second live member, with one second of margin, when refresh commands complete
within their execution budget. It is not an absolute deadline tied to the
original ownership proof: an arbitrarily paused command can apply a relative
timeout late. That failure mode still needs an independently enforced kernel
fence and live traffic regression coverage.

Deleting the complete isolated network namespace removes its WireGuard device
and firewall state. Exiting the RSCTF process alone does not establish that the
namespace was deleted: a container runtime, Pod sandbox, sidecar sharing the
namespace, or a host-network deployment can retain it. The Compose event sensor
explicitly shares the owner's network namespace. Existing capture-required live
members expire 15 seconds after their final applied refresh; this mechanism
does not fence every VPN route. PostgreSQL expiry and the watchdog provide an
additional policy cutoff while the network owner is running. Test namespace
teardown, paused refresh commands, and replacement traffic on the actual
deployment before assigning a route-recovery bound. The process recovery CI job
has VPN disabled and cannot establish that bound. Directly published challenge
ports outside the managed VPN/internal A&D network bypass this policy and are
unsupported for mandatory capture.

The refresh task requires current network ownership both before loading the
database snapshot and immediately before handing it to ipset. It discards
snapshots that take five seconds or more to prepare. If multiple service
identities share one endpoint, each needs its own live acknowledgement.
These checks cannot cancel a kernel write already in progress.

PostgreSQL generations are the acknowledgement boundary; notifications only
reduce wake-up latency. The owner polls pending generations every five seconds
and also recomputes the complete policy fingerprint every 30 seconds without
advancing a ticket. That safety audit bounds recovery when a process crashes in
the narrow gap after committing policy intent but before creating its ticket.

Expose Ingress only from the web release and name the singleton control/network
Service there:

```yaml
runtimeRole: web
ingress:
  enabled: true
  className: nginx
  annotations:
    nginx.ingress.kubernetes.io/proxy-read-timeout: "3600"
  statefulRoutes:
    enabled: true
    serviceName: rsctf-network
    servicePort: 8080
  hosts:
    - host: ctf.example.org
      paths:
        - path: /
          pathType: Prefix
```

The chart emits portable Prefix routes for `/api/stateful` (including KotH
recovery) and
`/hub/containerExec` before the web route. Hot scoreboard, state, targets, and
submit requests remain on the scalable web pool. Previously downloaded bundles
that still use the historical `/api/Game/.../Byoc/...` path must be regenerated,
or your ingress controller must add an exact/regex compatibility route to the
singleton. Inspect the rendered Ingress and test a real agent connection before
the event. The UDP VPN Service must also select the singleton network/control
release.

Scale only roles designed for it:

```bash
helm upgrade rsctf-web ./charts/rsctf --reuse-values --set replicaCount=6
helm upgrade rsctf-engine ./charts/rsctf --reuse-values --set replicaCount=4
```

## Database connection budget

`RSCTF_DB_MAX_CONNECTIONS` is per process. Budget the whole deployment:

```text
total application ceiling = sum(role replicas x role pool limit)
```

For example, four web replicas at 27 connections, two engines at 16, and one
VPN network callback owner at 36 can open 176 connections. Leave capacity for
migration, administration, PostgreSQL workers, and failure overlap during rolling updates.
Include every temporary `maxSurge` web/engine Pod in that rollout ceiling, not
only the steady-state replica count.
Use smaller role-specific pools before increasing PostgreSQL's limit blindly.
PgBouncer is supported only with `pool_mode=session`: RSCTF retains session
advisory locks for network/capture ownership and multi-stage operations. Set
`RSCTF_DB_POOL_MODE=session` when using it, or `direct` (the default) for direct
PostgreSQL connections. Declared `transaction` and `statement` modes fail startup.
This declaration cannot inspect a remote pooler's actual configuration; operators
must verify it. Session pooling retains an assigned backend for each connected
client and therefore does not eliminate the deployment's concurrent connection
budget. Transaction pooling requires separating all session-owning paths first.

Pool validation accounts for connections retained across nested operations. Let
`R=RSCTF_REPO_SCAN_CONCURRENCY` and
`P=RSCTF_PROVISIONING_CONCURRENCY`: use at least `5R+2P+3` for `engine`;
one checker-bearing scan can briefly retain four guards plus its model-write
checkout. Web needs `5R+2P+13`, reserving eight connections for the bounded
roster/account-lifecycle paths and four for runtime transitions. The singleton
all/control/engine suspicion reconciler reserves two connections for its
retained fence plus nested detector work. A non-VPN `control` therefore needs
`5R+2P+6`, or `+9` with VPN; `network`, which does not reconcile suspicion,
needs `5R+2P+4` / `+7`. The monolithic `all` role needs `5R+2P+18` without
VPN or `5R+2P+21` with it. The one-shot migration role needs two connections.
At the defaults (`R=1`, `P=4`), those base floors are 16 for engine, 26 for web,
19/22 for control, 17/20 for network, and 31/34 for `all`. API roles add at
least one connection. Capability authentication is then bounded to the
available headroom above that base, with a ceiling of 16. The Compose defaults
use 27 for web and 38 for VPN control; the monolithic default is 50.

## Graceful scale-down

On `SIGTERM`, a long-running role first makes `/healthz` return `503 shutting
down`, stops claiming new work, and drains HTTP connections. Background workers
receive the shutdown signal. An `all`/`engine` owned round pipeline may finish
for up to 250 seconds; split `control`/`network` drain workers for at most 30
seconds so singleton ownership can move promptly. The listener remains available
for a five-second endpoint-removal window after readiness drops, then long-lived
HTTP/WebSocket connections receive up to 20 seconds to drain. Remaining worker
work is aborted and recovered from its durable PostgreSQL lease by another owner.
`/livez` remains a process-only probe. Readiness responses include `x-rsctf-role` and
`x-rsctf-capabilities` headers for routing diagnostics.

Network-capable roles additionally require fresh proof that their dedicated
PostgreSQL session owns the exact network advisory lock. The monitor checks
every three seconds with a two-second query budget; proof expires after ten
seconds measured from query start. A late response cannot revive expired proof.
The monitor remains supervised and active throughout ordinary worker drain,
then stops when the ownership session is explicitly released. Unexpected
monitor exit or loss of proof terminates the process; readiness also rejects an
expired owner without waiting for the monitor task to run. These process bounds
do not establish kernel route withdrawal or external-agent reconnection bounds.

Network reconciliation keeps a local lock until each blocking kernel update
finishes, even if its caller disconnects. The owner rechecks its lease before
publishing changes and removing temporary blocks. It reads the generation
and acknowledges it on the reconciliation lock's transaction. It waits until
kernel work finishes to lock the cursor row, then checks that PostgreSQL still
shows the original owner session holding the singleton lock. An interrupted
update can leave blocks in place for the next reconciliation. A command already
running in the kernel may still finish after ownership expires. Verify
namespace teardown independently.

Each long-running split process registers a unique PostgreSQL heartbeat every
five seconds with its exact build/protocol fingerprint. Presence expires after
roughly 15 seconds, and an incompatible build never counts as a peer. `web` requires both
`(control or engine)` and `(control or network)`; a split `engine` additionally
requires `(control or network)` when VPN is enabled. An unexpected required
worker exit drops readiness and terminates that replica instead of leaving a
partially functioning process in service.

Allow five minutes for engine, control, or network roles so the orchestrator
does not cut off that bounded drain; the supplied Compose and Helm defaults do.
WebSockets reconnect to a ready replica. Never scale network below one while
VPN/BYOC is in use, and never scale every engine/control owner to zero during a
live A&D/KotH event.

### External client recovery

Use a disposable event, isolated namespaces and dedicated test clients on
a second host. Record the build digest, role layout, client versions and
monotonic elapsed times. Run the [process and kernel checks](https://github.com/dimasma0305/rsctf/blob/main/tests/load/README.md#network-recovery-drill)
first. Exercise owner loss, loss of database replies with the session held
open, and graceful replacement separately. Keep the old namespace alive in
one run, then repeat with namespace teardown. Use the supported singleton
handoff during a rollout. Never run two active owners.

1. Confirm one advisory lock and one ready network owner. Record a successful
   WireGuard exchange, authorized SSH session, BYOC heartbeat, authenticated
   proxy response and trusted worker report. Use only synthetic data.
2. Record the last valid owner proof and last acknowledged refresh. Fail on
   overlapping owners, admission through a revoked route or a stale assignment
   update. Require loss of process readiness within 10 seconds of the last
   proof and denial of capture-required traffic by 16 seconds after the final
   applied refresh. Include a suspended refresh command in a separate run.
3. After restoring connectivity and releasing the old session, allow 50 seconds
   for network and web readiness on an idle deployment. Allow 90 seconds for
   an idle planned handoff from the start of drain. Record time spent waiting
   for database session release separately. A dead session can outlast either
   target. Do not override ownership to meet a deadline.
4. Within 90 seconds of readiness require a fresh WireGuard exchange, successful
   SSH reconnect, BYOC heartbeat, proxy response and accepted worker report.
   Check the exact service assignment and one running workload per operation.
   Store only aggregate timings and pass counts. Investigate any missing
   observation before enabling the topology.
