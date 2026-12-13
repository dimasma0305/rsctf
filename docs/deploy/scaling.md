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

## Supported roles

| Role | Replicas | Responsibilities |
| --- | ---: | --- |
| `all` | Exactly 1 | API, React client, hubs, maintenance, all A&D/KotH rounds, VPN/BYOC/SSH, packet capture, and migrations |
| `web` | 1 or more | Public API, React client, and hubs; no round or deployment-maintenance ownership |
| `control` | Exactly 1 | Stateful BYOC/container-exec API, maintenance, all round processing, VPN/BYOC/SSH, packet capture; no migrations |
| `engine` | 1 or more | Health/metrics endpoints, durable jobs, maintenance, and managed-container A&D/KotH rounds |
| `network` | Exactly 1 | Stateful BYOC/container-exec API, VPN/BYOC/SSH, packet capture, and rounds for games containing BYOC services |
| `migrate` | One-shot | Apply PostgreSQL migrations and exit |

`control` is the simple split companion for `web`. The advanced topology replaces
it with `engine` plus `network`; never run `control` alongside those roles.
PostgreSQL locks, unique constraints, and durable round leases allow engine
workers to be active-active. The network role remains singleton because
WireGuard, firewall rules, SSH listeners, and live yamux tunnels are process-local.

The composition-root worker registry (`src/runtime_workers.rs`) assigns challenge
imports, revision effects, repository pushes/scans, mutation retention, mail
delivery, and control jobs to `all`, `control`, `engine`, and `development`.
Neither `web` nor `network` consumes those queues. PostgreSQL claims coordinate
multiple eligible engine replicas; process-local wakeups are hints, backed by
polling. The advanced topology therefore has consumers for the same durable
work as the simple split deployment.

Control jobs have deployment-wide admission limits: two gameplay jobs
(`AdReset`, `AdReconcile`), two build jobs, and one maintenance job
(`VariantGeneration`, `SecurityDerivation`). Adding web or engine replicas does
not raise those limits. Within a lane, games without running work take priority,
then the oldest queued job runs. Supervised workers stop claiming on shutdown.
An unstarted claim can be returned immediately; an interrupted external operation
retains its lease until the existing 15-minute crash-recovery window expires.

Ended A&D/KotH workloads have a separate cleanup supervisor. A pass claims at most
16 individual rows and has a 270-second budget, with a 240-second per-item budget.
Failed items back off independently, up to 15 minutes. A timed-out item's
10-minute lease is retained because an external operation may still be finishing.
Final snapshots and capture teardown fences remain prerequisites for destruction;
backend identities survive failures. This worker does not block the maintenance
chain's accepted-participation recovery.

See [monitoring](monitoring.md) for authenticated metrics on every serving role.

Scheduler ownership is per game, not per service. If any A&D service in a game
is BYOC/self-hosted, the network role owns that whole game's rounds; engine
replicas do not split the managed services from that same game. Put independently
scalable managed and self-hosted services in separate games.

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
- the same container backend and challenge namespace/daemon view.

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
blobs: reference-aware RSCTF retention owns their deletion. These upload primitives
do not yet offload captures or remove the shared-filesystem requirement.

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

Roles are a startup boundary, not an internal RPC boundary. Public API handlers
still perform synchronous container operations. Consequently, each API role that
serves those endpoints must be able to address the same backend:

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
`RSCTF_SHARED_DOCKER_DAEMON=true`. Set that acknowledgement only when every web
replica and every container owner addresses the same daemon; the maintained
single-host Compose Docker override does so. Kubernetes and independent Docker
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

### Host-port publishing cost

Every non-VPN Docker challenge publishes one random host port, and the Docker
daemon's default userland proxy forks one `docker-proxy` process per published
port. At a few hundred concurrent containers that becomes daemon CPU,
ephemeral-port, and iptables pressure. The platform proxy still needs the
published address, so the publish itself cannot be removed yet, but the
per-port process can: set `"userland-proxy": false` in
`/etc/docker/daemon.json` on challenge hosts and restart Docker in a planned
window. Kernel NAT then serves the published ports without a helper process.
Do not share one bridge across mutually untrusted challenges to save networks.

## Migration ownership

The `all` role can migrate an empty or already-quiesced installation at startup;
that is not authorization for an overlapping upgrade. Split roles never
migrate. Migrations 0089–0091 require a stop-the-world maintenance cutover:
drain and stop the old application, take the database and file backup, run one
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

Authorization mutations publish an immediate cross-replica disconnect hint,
but PostgreSQL remains authoritative. Every established BYOC tunnel revalidates
its team, game window, challenge, service, and token at least every 15 seconds;
therefore a lost Redis hint can delay revocation by no more than that lease
interval. Size operational response procedures around this explicit bound.

The included Compose files move the stable `rsctf-network` DNS alias from the
all-in-one process to `rsctf-control` when the role overlay is enabled. Caddy
resolves both that singleton alias and the web service dynamically, so recreated
or scaled containers do not leave stale addresses behind. The shipped Caddyfile
refreshes Docker's embedded DNS every second and bounds a retired-container dial
to 500 milliseconds, leaving enough of the three-second retry budget to select a
surviving replica. For another proxy,
use an equivalent regex/path rule, preserve WebSocket upgrades, refresh service
discovery during scale changes, and give agent connections a long idle timeout.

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
