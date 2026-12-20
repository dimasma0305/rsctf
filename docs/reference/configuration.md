# Configuration reference

rsctf reads startup configuration from environment variables. Docker stores them in `deploy/.env`; Helm maps chart values and Secrets into the Pod environment.

Restart rsctf after changing a startup value. Settings changed in **Admin → Settings** are stored in PostgreSQL and usually take effect through the application UI/runtime instead.

## Core service

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_ROLE` | `all` | `all`, `web`, `control`, `engine`, `network`, one-shot `migrate`, or loopback-only `development`; see the [scaling guide](../deploy/scaling) and [source-development guide](./source-development) |
| `RSCTF_BIND` | `0.0.0.0:8080` | HTTP listen address inside the process/container |
| `RSCTF_DATABASE_URL` | Local development URL | PostgreSQL connection URL; required in deployment |
| `RSCTF_DB_MAX_CONNECTIONS` | `50` | Per-process database connection cap; computed minimum and KotH authentication headroom described below |
| `RSCTF_REDIS_URL` | Unset | Redis cache URL; when configured, Redis is required for readiness and reconnects after an outage |
| `RSCTF_DISTRIBUTED_RATELIMIT` | `false` | Share rate limits through Redis for multiple replicas |
| `RSCTF_AD_SUBMIT_BURST_FLAGS` | `400` | Immediate per-participation A&D flag-work budget before the fixed 10 flags/s refill (`100..3200`) |
| `RSCTF_SUSPICION_RECONCILE_SECONDS` | `30` | All/control/engine full-history anti-cheat sweep interval (`1..3600` seconds); durable outbox jobs still poll once per second |
| `RSCTF_SUSPICION_FINALIZE_GRACE_SECONDS` | `360` | Pause after configured game end before the barrier-backed final anti-cheat pass (`1..3600` seconds) |
| `RSCTF_AUTH_IP_BACKSTOP_PER_MINUTE` | `120000` | High shared-source ceiling after credential validation (`12000..1000000`) |
| `RSCTF_CREDENTIAL_IP_ADMISSION_PER_MINUTE` | `30000` | Cheap shared-source ceiling before bearer verification/token lookup (`3000..1000000`) |
| `RSCTF_KOTH_CAPABILITY_IP_ADMISSION_PER_MINUTE` | `6000` | Dedicated shared-arena ceiling before managed Leaderboard KotH capability lookup (`3000..1000000`) |
| `RSCTF_JWT_SECRET` | Insecure development placeholder | Session signing secret; deployment validation requires at least 32 bytes and rejects known defaults |
| `RSCTF_IDENTITY_HASH_KEY` | Required | Dedicated 32+ byte HMAC key for pseudonymous identity evidence; keep stable across replicas, restarts, and JWT rotations |
| `RSCTF_JWT_TTL_SECS` | `604800` | Session lifetime in seconds; must be positive |
| `RSCTF_PUBLIC_URL` | Derived from request | Canonical browser-facing `http://` or `https://` origin |
| `RSCTF_NETWORK_IPS` | Empty | Up to 16 additional IPv4 addresses for [player VPN and worker enrollment](#player-vpn-and-worker-addresses) |
| `RSCTF_COOKIE_SECURE` | `true` | Send session cookies only over HTTPS; set `false` only for local HTTP |
| `RSCTF_TRUSTED_PROXY_CIDRS` | Empty | Immediate proxies allowed to set forwarded client addresses |
| `RSCTF_STORAGE_ROOT` | `./files` | Persistent local blob directory |
| `RSCTF_STORAGE_BACKEND` | `auto` | `auto`, `local`, or `s3`; `auto` selects S3 when any S3 setting is present |
| `RSCTF_SHARED_STORAGE` | `false` | Required explicit acknowledgement for split roles that every replica mounts the same `RSCTF_STORAGE_ROOT` |
| `RSCTF_SHARED_DOCKER_DAEMON` | `false` | Allow daemon-local immutable image IDs in a split Docker role only after verifying that every builder and container owner addresses one shared Docker daemon |
| `RSCTF_STATIC_DIR` | `web/build` | Built frontend directory; the official image sets this internally |
| `RSCTF_MIGRATE` | `1` | Set `0` to skip automatic startup migrations |
| `RUST_LOG` | `info` | Rust tracing filter, such as `info,rsctf=debug` |

Split roles require Redis and `RSCTF_SHARED_STORAGE=true`; the event bus automatically uses Redis Pub/Sub to
fan best-effort hub notifications between processes. Enable distributed rate
limiting for every API-serving split role. The maintained Compose and Helm role
profiles do this automatically.

`RSCTF_SHARED_DOCKER_DAEMON` is a safety acknowledgement, not discovery. Leave
it disabled for Kubernetes and for independent node-local Docker daemons. Those
topologies must prebuild and push challenge images, then configure a concrete
`registry/name@sha256:...` reference. rsctf does not currently push archive
builds to a registry. A successful build/pull stores its immutable runtime
reference in PostgreSQL; changing `containerImage` clears that pin and queues a
new resolution.

## Player VPN and worker addresses

Set the primary website and public service endpoints as usual. List each
additional website IP once. Use the same settings on all replicas.

```dotenv
RSCTF_PUBLIC_URL=https://ctf.example.org
RSCTF_NETWORK_IPS=192.168.50.2,10.20.0.2
RSCTF_AD_VPN_SERVER_ENDPOINT=vpn.example.org:51821
RSCTF_WORKER_PUBLIC_ENDPOINT=workers.example.org:9443
```

Compose reads the list from `deploy/.env`. Helm uses
`config.networkIps: ["192.168.50.2", "10.20.0.2"]`. Restart rsctf after changing
the list. Leave it empty to use only the primary endpoints.

Serve each IP on the same scheme and web port as the primary site. Preserve
the browser's Host, Origin and Referer through the reverse proxy, including
WebSocket upgrades. The web and worker TLS certificates must cover their
respective IP addresses. Publish the VPN UDP and worker TCP ports on the
selected interfaces and restrict them to the intended networks. HTTP aliases
require private IPv4 or shared address space. This setting does not enable
HTTP enrollment or change trusted networks.

In **Admin → Settings → Platform → Player VPN and worker addresses**, select
the addresses to advertise and save. All listed addresses are selected until
you save a selection. After that, explicitly select newly added addresses.
Opening `https://10.20.0.2` with that IP selected gives a new player profile
with endpoint `10.20.0.2:51821` and enrolls workers at `10.20.0.2:9443`.
Each profile has one endpoint. Other visits use the primary endpoints.
Disabling an address here leaves web access, open ports, existing profiles
and enrolled workers unchanged. Download a new profile to switch networks.

## ZIP patch build budgets

`RSCTF_AD_PATCH_BUILD_LIMITS` is a JSON object read by the `all` or `control`
role. Unspecified fields use these defaults:

```json
{"baseArchiveMiB":2048,"outputArchiveMiB":2048,"expandedLayersMiB":4096,"workStorageMiB":8192,"memoryMiB":10240,"snapshotter":"overlayfs"}
```

Field names are case-sensitive. Invalid values or unknown fields fail the build
with `BuildConfigurationInvalid`. Archive budgets must be 1–2048 MiB, expanded
layers 1–8192 MiB, work storage 512–32768 MiB, and memory 1024–65536 MiB.
The memory ceiling must exceed the storage ceiling by at least 512 MiB.
Keep these values identical across cooperating replicas. Compose accepts the
JSON through its environment file; Helm installations can use the role's extra
environment variables.

The `snapshotter` field selects `overlayfs` or `native`. Choose `native` for
hosts where rootless OverlayFS cannot remove files inherited from the starter.
It copies snapshots inside the private build volume and can need more storage.
Both modes require nested user namespaces.

Each build's private `/work` tmpfs uses `workStorageMiB` as its size limit and
its cgroup uses `memoryMiB` as its memory limit; swap is disabled. These are
ceilings, not preallocated RAM. The memory budget covers filesystem pages,
BuildKit, and the compiler. The Docker host must have at least the configured
memory limit plus 512 MiB of total RAM. Provision additional RAM for live services
and the database; this total-RAM check does not reserve capacity for other workloads.

Before starting, the work budget must accommodate an admission floor of
`max(1536 MiB, base archive + twice expanded base layers + output budget + source + 256 MiB)`.
The image's size does not predict temporary compiler output or intermediate
snapshots: provision enough work storage for the approved recipe, even when
those files are removed from the final image. Increasing `workStorageMiB`
increases the actual filesystem limit; adjust `memoryMiB` alongside it.

Image transfers and verification use private, unlinked files under
`RSCTF_STORAGE_ROOT/patch-builds`, never the application's small `/tmp` tmpfs.
Provision at least 8 GiB of free disk there at the default archive budgets,
plus database, WAL, Docker image, and service storage. Each spool checks free
space before allocation and has a hard byte ceiling. Closing or cancelling a
build releases its spools. The build container cannot access that host directory.

Players receive distinct fixed errors for oversized bases, oversized output,
storage exhaustion, memory exhaustion, and insufficient configured capacity.
Compiler output and host paths remain private. Edit policy, approved image
identity, offline compilation, image hashes, and explicit activation still apply.
Control logs record each attempt's exact work and memory limits. On ordinary
capsule failure they also record allowlisted stages and numeric used/free block
and inode counters for the work and diagnostic filesystems. `build_or_export`
covers the BuildKit solve and OCI export together; it is not an individual
Dockerfile command. Abrupt kills may prevent the final counters being emitted.
Host-side export, retrieval, verification, and import stages are logged separately;
spool admission failures include numeric required and available disk space.

## S3 blob storage

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_S3_BUCKET` | Unset | Required bucket when S3 is selected |
| `RSCTF_S3_ACCESS_KEY` | Unset | Required access-key ID; provide through a Secret |
| `RSCTF_S3_SECRET_KEY` | Unset | Required secret key; provide through a Secret |
| `RSCTF_S3_REGION` | Provider default | Optional region |
| `RSCTF_S3_ENDPOINT` | AWS default | Optional S3-compatible endpoint, including MinIO |
| `RSCTF_S3_PREFIX` | `assets` | Object-key prefix for content-addressed blobs |
| `RSCTF_ASSET_SIGNED_URL_TTL_SECS` | `0` (disabled) | `30..3600` enables short-lived direct S3 URLs for authorized, static challenge attachments |

Once any S3 setting is present, incomplete configuration fails startup instead
of falling back to local disk. S3 stores blob assets only. Persist and share
`RSCTF_STORAGE_ROOT` as well when replicas use repository worktrees, checker
files, packet captures, or snapshots.
Startup and readiness probe a small `.rsctf-health` object. Switching an
existing local installation to S3 requires copying its existing content hashes
first; rsctf does not silently dual-read or migrate historical objects.

Direct delivery is deliberately opt-in. RSCTF still performs the live user and
participation check, records the download event, and then returns a temporary
credential that authorizes only that immutable object for the configured TTL.
The redirect itself is `private, no-store`. Dynamic per-team attachments,
writeups, branding, range requests carrying `If-Range`, and all local-storage
downloads stay on the normal RSCTF stream. Enabling the option with a non-S3
backend fails startup instead of silently changing behavior. A generated URL
must be absolute HTTPS; an HTTP/custom-endpoint URL is rejected and the request
falls back to the authenticated RSCTF stream.

Keep the bucket private and the TTL short. If a CDN fronts S3, it must validate
the S3 signature before serving a hit. Do not configure a CDN rule that ignores
the signature query string before authorization: that would turn a protected
attachment into a public cache object. The safe default (`0`) preserves the
existing proxy boundary. Uploaded objects carry `private, no-store` metadata,
so direct S3 delivery offloads bandwidth but does not silently create a shared
cache. A provider-specific cache override is safe only behind signature
validation and must retain the same short authorization window.

## Registration

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_ALLOW_REGISTER` | `true` | Allow public account registration through any method; the empty-database admin bootstrap remains possible |
| `RSCTF_ALLOW_PASSWORD_REGISTRATION` | `true` | Allow public username/password account creation. Disable after configuring Google or Discord to require OAuth for new accounts; existing password login and first-admin bootstrap remain available |
| `RSCTF_BOOTSTRAP_TOKEN` | Unset | 32+ character secret required for the first administrator while the user table is empty; ignored for later registrations |
| `RSCTF_EMAIL_CONFIRM` | `false` | Require email-confirmation behavior for later accounts |
| `RSCTF_ACTIVE_ON_REGISTER` | `true` | Make later registered users active immediately |
| `RSCTF_USE_CAPTCHA` | `false` | Startup fallback for CAPTCHA enforcement. The installer writes the disabled default explicitly; a policy saved in the Admin UI takes precedence |

## Irreversible event purge

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_ALLOW_COMPETITION_HISTORY_PURGE` | `false` | Allow only Super Admins to permanently delete a competition in any state, including live or finished events. |
| `RSCTF_DEV_ALLOW_COMPETITION_HISTORY_PURGE` | `false` | Set to `true` before starting the source development launcher to enable the same Super Admin action on dev. |

Open the competition settings and choose **Event actions → Delete competition**.
Type the exact saved title and choose **Permanently delete**. This immediately
ends play, hides the competition, disables its challenges, and removes its
services, scores, submissions, and history. This cannot be undone.

The API requires a stable `operationId`, the current `expectedConfigurationRevision`,
and the exact saved title in `confirmationTitle` on `POST /api/edit/games/{id}/purge`.
If teardown is interrupted, retry with the same operation ID and request.

Keep this disabled on ordinary and production deployments. The regular
`DELETE /api/edit/games/{id}` endpoint continues refusing to erase an event
that started or recorded competition evidence, regardless of this setting.

`RSCTF_ADMIN_CONFIRM` is loaded into the startup configuration, but the current
live registration path does not consume it. Configure account approval with the
active account policy in the Admin UI and test it with a normal account.

## Dynamic containers

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_CONTAINER_BACKEND` | `docker` | `none`, `auto`, `docker`, `kubernetes`, or `worker`; deployment overlays may select a different backend explicitly |
| `RSCTF_RUNTIME_PROFILES` | `[]` | Administrator-configured per-challenge Docker/Kubernetes/Kata profiles; see [runtime profiles](../deploy/runtime-profiles.md) |
| `RSCTF_CONTAINER_MAX_MEMORY_MB` | `4096` | Global upper bound for one challenge container |
| `RSCTF_CONTAINER_MAX_CPU_COUNT` | `8` | Global CPU-count upper bound for one challenge container |
| `RSCTF_DOCKER_PUBLIC_ENTRY` | Unset | Hostname/IP advertised for Docker-published challenge ports |
| `RSCTF_DOCKER_PROXY_BIND` | Unset outside Compose | Private IPv4 host interface used for PlatformProxy-only Docker ports; required when that mode launches a local Docker challenge |
| `RSCTF_DOCKER_PROXY_LINKS` | Unset | Ordered list of 1–64 comma-separated preconfigured network names for [isolated proxy links](../deploy/scaling.md#isolated-docker-proxy-links). Each name corresponds to one private proxy interface and one workload slot. |
| `RSCTF_CHALLENGE_PROXY_SUBNET` | Compose-managed private `/24` | Dedicated bridge CIDR admitted by the PlatformProxy host-firewall guard; must contain the proxy bind |
| `RSCTF_CHALLENGE_PROXY_BRIDGE` | `rsctf-proxy0` in deployment Compose | Linux bridge interface admitted by the PlatformProxy host-firewall guard; letters/digits/dot/underscore/dash, at most 15 characters |
| `RSCTF_PROXY_FIREWALL_RECONCILE_SECONDS` | `2` | Interval at which the Docker firewall sidecar validates and restores its bind-scoped `INPUT` and `DOCKER-USER` rules |
| `RSCTF_DOCKER_SCOPE` | Hash of `RSCTF_JWT_SECRET` | Stable installation identity for Docker workload labels and recovery names; use one value across replicas and a different value for every installation sharing a daemon |
| `RSCTF_K8S_NETWORK_POLICY_ENFORCED` | Required `true` for Kubernetes backend | Operator acknowledgement that a cross-Pod probe proved the cluster CNI enforces `networking.k8s.io/v1` NetworkPolicy; startup fails without it |
| `RSCTF_PROVISIONING_CONCURRENCY` | `4` | Concurrent provisioning operations |
| `RSCTF_DOCKER_READ_CONCURRENCY` | `16` | Concurrent short-lived Docker read calls (`inspect`, one-shot `stats`, `list`, bounded `logs`/file downloads, `df`, `info`) per process (`1..256`) |
| `RSCTF_DOCKER_READ_DEADLINE_SECS` | `5` | Deadline for one Docker read call; the response stream is dropped on expiry (`1..3600`) |
| `RSCTF_DOCKER_READ_QUEUE_WAIT_SECS` | `2` | Longest a Docker read waits for a free slot before the request receives a retryable `503` with `Retry-After` (`1..3600`) |
| `RSCTF_DOCKER_LIFECYCLE_CONCURRENCY` | `4` | Concurrent Docker lifecycle calls (`create`, `start`, `remove`, network create, image remove/prune, pull) per process (`1..256`) |
| `RSCTF_DOCKER_LIFECYCLE_DEADLINE_SECS` | `30` | Deadline for one Docker lifecycle call other than a pull (`1..3600`) |
| `RSCTF_DOCKER_LIFECYCLE_QUEUE_WAIT_SECS` | `15` | Longest a Docker lifecycle call waits for a free slot before it is rejected as retryable overload (`1..3600`) |
| `RSCTF_DOCKER_PULL_DEADLINE_SECS` | `600` | Deadline for one immutable image pull; the pull holds a lifecycle slot (`1..3600`) |
| `RSCTF_LOCAL_CONTAINER_CPU_MILLIS` | No cap | Optional aggregate CPU allocation cap in millicores (`1..4096000`); unset, blank or `0` disables it |
| `RSCTF_LOCAL_CONTAINER_MEMORY_BYTES` | Host memory minus the reserve | Aggregate memory ceiling in bytes for local Docker challenge containers; an explicit value is used verbatim |
| `RSCTF_LOCAL_CONTAINER_SLOTS` | No cap | Optional maximum simultaneously reserved local Docker containers (`1..65535`); unset, blank or `0` disables it |
| `RSCTF_LOCAL_CONTAINER_RESERVE_FRACTION` | `0.25` | Share of host memory kept back for Docker, rsctf, PostgreSQL, Redis, networking, and maintenance when the memory ceiling is derived (`0..0.9`) |
| `RSCTF_LOCAL_CONTAINER_RESERVE_CPU_MILLIS` | Deprecated | Accepted for compatibility but no longer reserves CPU or derives a container-count cap |
| `RSCTF_LOCAL_CONTAINER_RESERVE_MEMORY_BYTES` | `2147483648` | Absolute memory reserve floor (2 GiB) used when the fractional reserve is smaller |
| `RSCTF_REPO_SCAN_CONCURRENCY` | `1` | Concurrent long-lived shared checkout scans per process (`1..4`) |
| `RSCTF_REPO_CONTENT_MIB` | `1024` | Materialized repository content and immutable checkout snapshot disk budget; excludes `.git` |
| `RSCTF_REPO_FILE_MIB` | `256` | Maximum individual file in a repository checkout, in MiB |
| `RSCTF_REPO_GIT_MIB` | `512` | Separate Git metadata/object budget in MiB, enforced during downloads too |
| `RSCTF_TRAFFIC_CAPTURE_ENABLED` | `false` | Allow the singleton `all`/`control`/`network` worker to collect packet captures for challenges that enable it; Compose deployments must also select the matching capture overlay that grants `NET_RAW` |
| `RSCTF_CAPTURE_DEVICE` | `any` | libpcap device used by the singleton capture owner |
| `RSCTF_CAPTURE_RECONCILE_SECONDS` | `2` | Durable capture desired-state recovery interval (`1..60` seconds) |
| `DOCKER_HOST` | Local socket | Docker daemon endpoint used by the Docker backend |

### Repository checkout budgets

Repository checkout budgets above are disk limits. They are separate from the
per-challenge build archive expansion limits (256 MiB total, 64 MiB per entry).
Changing a repository budget does not disable archive validation. After raising
a checkout budget, use **Scan** on the binding to retry a previously rejected revision.

Each changed ref uses a fresh depth-one checkout on the same filesystem. RSCTF
validates its commit, manifests, snapshot paths, clean working tree, and quotas
before atomically publishing it. Failed downloads or validation leave the last
usable checkout available. Unchanged, clean checkouts need only a remote-head
probe and local validation. Push-on-edit retains the selected branch; tags and
pinned commits remain detached.

Before cloning, the filesystem must have room for the Git budget plus twice the
content budget (staging and an immutable scan snapshot), active reservations,
and a 256 MiB safety reserve. With defaults, this requires **2.75 GiB free** beyond
the existing checkout and other reservations. Low-space errors stop before
cloning. Download monitoring continues to enforce Git/content quotas and the
free-space reserve. These checks do not reserve disk against unrelated host
processes, so keep operational free-space alerts enabled.

The shared repository filesystem must support Linux atomic directory exchange
(`renameat2`, `RENAME_EXCHANGE`). RSCTF fails closed when it cannot replace a
checkout atomically. It reclaims retired and interrupted staging directories
only when private ownership markers identify the binding and no writer holds
their lease. Startup recovery also covers paused bindings. Do not manually move
or modify managed workspace markers while RSCTF is running.

Repository tracing records live/staged Git and content bytes, available filesystem
space, failure stage, and cleanup outcome. Quota errors distinguish the inspected
file's size from cumulative usage. Credentials are excluded from persisted origin
URLs and diagnostics.

Repository scans distinguish competition-policy blocks from transient failures.
An unchanged blocked revision is checked with a metadata-only ref probe rather
than cloned and imported again. A new revision, an unlocked/detached affected
game, a binding credential/ref change, or a manual **Scan** permits another attempt.

### Local Docker aggregate capacity

Local Docker has **no aggregate CPU or running-container-count cap by default**.
Challenge CPU limits are ceilings on CPU time, not dedicated cores: containers
share the available CPU. For example, four hills with limits of 2 + 2 + 1 + 1
CPUs do not block another launch on an 8-core host just because their limits
add up to 6. More busy containers still compete for the same physical CPU time.
Docker continues to enforce each container's individual CPU and memory limits.

Aggregate memory admission remains enabled. Its default subtracts the larger
of 25% or 2 GiB from host memory, with a 1 GiB minimum for development hosts.
This checks allocated memory ceilings, not instantaneous RAM usage. A launch
can still be rejected when that memory budget is full. Docker operation queues,
authorization, and per-team instance rules also continue to apply.

Administrators can opt into CPU or count caps with the variables above. Explicit
positive values remain exact caps after upgrades; clear them or set them to `0`
to disable those caps. Set values in the deployment `.env` and recreate all
web/control replicas sharing the daemon with the same configuration. The shipped
Compose files pass these settings to both roles. Memory overrides must be positive.

Every local challenge path (player, exercise, shared, A&D/KotH services, and
admin tests) records CPU, memory, and container count in PostgreSQL under the
host's capacity row lock. Only enabled ceilings are enforced. Replicas sharing
one daemon (`RSCTF_DOCKER_SCOPE`) cannot race past a memory or optional cap, and
an exact retry never double counts. Exhaustion returns a retryable `503` with
`Retry-After` and identifies memory, an optional CPU cap, or an optional count
cap; a request larger than an enabled ceiling returns a non-retryable `503`.

Explicit ceilings are validated at startup and are not reduced by the reserve.
Reservations are released when the container is removed or its launch fails;
the periodic orphan sweep reconciles the rest against the labeled runtime
inventory (a launch that crashed before recording its container id is adopted
by operation label, vanished containers are released after a five-minute grace,
and abandoned pre-launch rows age out). Startup fails on an invalid value.

### On-demand image builds and bounded cleanup

Docker installations can enable **Admin → Settings → Container policy → Build
images on first start**. This defers only rsctf-managed, archive-backed Jeopardy
`StaticContainer` and `DynamicContainer` images. A&D services, KotH hills,
checker images, external registry images, workload specifications, and any image
without a complete immutable source archive remain eager or operator-managed.
The first eligible player start performs the build; an in-process single-flight
plus a PostgreSQL image lock collapses concurrent starts across replicas into
one build. Later starts use the published immutable image ID. If that local
image disappears or needs new ownership labels, the same setting defers its
repair until a player starts it or an administrator explicitly retries it.
This applies to practice events too, even when idle cleanup is disabled.

Enable **Clean idle images and build cache** to run a sweep every 15 minutes.
The default image lease is 24 hours and is renewed by a successful build or an
authorized start attempt. Cleanup refuses every image used by a running or
stopped container and every challenge image whose exact archive, context,
managed tag, and published digest cannot prove that it can be rebuilt. It also
never treats A&D/checker images as disposable. Outside storage pressure, only
unused build cache older than its configured retention is pruned. Below the
configured free-space floor, RSCTF prunes unused build cache. Each pass can
also retire up to 32 untagged archive images built by this installation
whose creation time is older than the configured retention period. The sweep checks the immutable image IDs
used by challenges, checkers, and generators as well as running and stopped
containers. An in-progress build keeps its output while it publishes its tag.
Operators manage untagged images from other tools and installations.

The Builds page shows free storage, private/reclaimable Docker build-cache
bytes, image leases, and container use. **Clean storage now** runs the same
bounded sweep. The report counts removed images and their logical sizes
separately from build-cache bytes Docker actually reclaimed. Image layers can
be shared. These controls
require the Docker backend and a local Unix Docker socket; Kubernetes and
remote-daemon installations must use their registry/runtime retention policy.

Short-lived Docker Engine API work runs behind two admission classes with the
bounds above. Reads and lifecycle calls have separate concurrency slots, queue
waits, and per-call deadlines; an invalid or out-of-range override is logged
once and replaced by the default. A request that cannot obtain a slot in time
receives the platform's retryable overload response (`503` with `Retry-After`),
and a call that exceeds its deadline drops its daemon response stream before
returning the same retryable shape. Background sweeps log one warning per class
per 30-second window instead of retrying immediately. Interactive exec sessions,
A&D snapshot exports, and variant-generator exit waits keep their own admission
and cancellation owners and are not subject to these deadlines. Per-class
in-flight, queued, admitted, completed, overloaded, timeout, cancellation,
queue-wait, and daemon-latency counters are exposed under `docker` in
`GET /api/admin/realtime/metrics`.

If the selected explicit backend is unavailable, startup fails. `auto` can fall back to no container manager and is prohibited when the integrated VPN is enabled. rsctf hashes the Docker scope before writing it to labels. Set an explicit scope before rotating the JWT secret so already-running workloads remain discoverable; all replicas and the control owner must use the same scope.

Live packet collection currently requires the Docker backend, visibility of the
A&D service traffic on `RSCTF_CAPTURE_DEVICE`, and `CAP_NET_RAW`. PostgreSQL
generations coordinate the singleton owner across replicas; API teardown waits
for the owner to join an obsolete capture thread before destroying its container.
The owner uses a fixed 12-second database lease (refreshed every three seconds),
and the VPN's exact live-endpoint ipset uses a fixed 15-second kernel timeout.
Those safety bounds are deliberately not operator-tunable. An endpoint whose
challenge requires capture is routed only after libpcap startup has published
the exact service/container/host/port acknowledgement for the current epoch.
Failed owner cleanup keeps capture alive for the corresponding fixed expiry
window (16 seconds for kernel-only uncertainty, 28 seconds when lease expiry is
also required), then releases ownership and terminates the unhealthy replica.
Capture files remain under the shared `RSCTF_STORAGE_ROOT` even when blob storage
uses S3.

## A&D engine and VPN

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_AD_VPN_ENABLED` | `false` | Enable integrated VPN policy coordination; an `all`/`control`/`network` role owns the WireGuard hub |
| `RSCTF_AD_VPN_REQUIRED` | `false` | Fail startup if VPN initialization fails; requires VPN enabled |
| `RSCTF_AD_VPN_CLIENT_CIDR` | `10.13.37.0/24` in code | Shared address pool for personal player and BYOC hosting peers, including reserved historical personal addresses; size for players, not only teams |
| `RSCTF_AD_VPN_SERVICES_CIDR` | `10.13.40.0/24` | Docker A&D service network |
| `RSCTF_AD_VPN_SERVICES_NETWORK` | `<Compose project>-ad` (`rsctf-ad` outside Compose) | Docker A&D service network name; keep it unique per installation sharing a daemon |
| `RSCTF_AD_VPN_EGRESS_NETWORK` | `rsctf-ad-egress` | Legacy Docker bridge name; competitive Docker egress now fails closed and never joins this shared bridge |
| `RSCTF_AD_VPN_LISTEN_PORT` | `51820` | WireGuard UDP listen port |
| `RSCTF_AD_VPN_SERVER_ENDPOINT` | Derived | Public `host:port` placed in player configurations |
| `RSCTF_AD_VPN_DNS` | `1.1.1.1` | DNS server placed in BYOC hosting profiles; personal profiles use the same-origin VPN DNS hub when configured |
| `RSCTF_AD_VPN_ALLOWED_IPS` | Derived routes | Optional additional routes in BYOC hosting profiles; personal profiles use `RSCTF_EVENT_VPN_ALLOWED_IPS` |
| `RSCTF_KOTH_REPORTER_BASE_URL` | Unset | Private absolute HTTP(S) origin, without a path/query/credentials, that managed Leaderboard targets use for capability exchange, context reads, and evidence submission. Configure the same value on the lifecycle-owning role and web roles that serve organizer status; web roles treat it only as a capability flag. Kubernetes requires a cross-namespace Service origin such as `http://rsctf-network.rsctf-system.svc:8080`; callback policy allows that Service port and rsctf's configured bind/target port to cover Service translation. Leaving it unset keeps legacy external reporting only. |
| `RSCTF_EVENT_VPN_CREDENTIAL_KEY` | Unset | Independent persistent 32+ character key for personal peer encryption and short-lived proof signing; required for player Toolkit downloads even with the API VPN gate off |
| `RSCTF_EVENT_VPN_PROOF_URL` | Unset | Public HTTPS rsctf browser origin used after a live WireGuard handshake; required before an event can enable its VPN gate |
| `RSCTF_EVENT_VPN_ALLOWED_IPS` | VPN client CIDR plus service routes | Additional narrow event-service routes; never include the WireGuard endpoint address, and default routes are rejected |
| `RSCTF_EVENT_SENSOR_TOKEN` | Unset | Independent 32+ character bearer credential shared only by the network owner and optional sensor sidecar |
| `RSCTF_EVENT_SENSOR_API_URL` | `http://127.0.0.1:8080` | Loopback HTTP or HTTPS machine API used by the sidecar |
| `RSCTF_EVENT_SENSOR_INTERFACE` | `wg0` | Capture interface for aggregate event telemetry |
| `RSCTF_EVENT_SENSOR_ASN_FILE` | Unset | Optional local `CIDR,ASN,CLASS` prefix file; rsctf performs no remote lookup |
| `RSCTF_SOLVE_RECEIPT_ISSUER_TOKEN` | Unset | Independent 32+ character machine credential for trusted challenge verifiers |
| `RSCTF_AD_SSH_PORT` | `2222` | A&D SSH bastion listen port |
| `RSCTF_AD_SSH_PUBLIC_HOST` | VPN hub with same-origin ingress, otherwise Docker public entry | Advertised SSH host without a port. Leave empty for the bundled private gateway. Set the same host and SSH port on every API and network replica |
| `RSCTF_AD_BYOC_AGENT_IMAGE` | Same-release GHCR digest in official images; none in direct source/local builds | Immutable `repository@sha256:...` relay-agent override. Tagged official server images embed the exact amd64/arm64 agent index produced by their workflow. Direct builds fail BYOC bundle generation until this points to an agent built from the same ACK-capable release. |
| `RSCTF_AD_TICK_SECONDS` | Engine/game setting | Default A&D tick timing override (`30..600` seconds); persisted round boundaries are anchored to this cadence |
| `RSCTF_AD_CHECKER_TIMEOUT_SECONDS` | `30` | Per-check timeout; set deliberately below the event tick only after checker validation |
| `RSCTF_AD_CHECKER_CONCURRENCY` | CPU-scaled, `32..128` | Maximum concurrent A&D/KotH probes (`1..256`) |
| `RSCTF_CHECKER_UID_BASE` | `60000` | First otherwise-unused numeric UID reserved for isolated checker processes; changing it requires restart |
| `RSCTF_CHECKER_PROCESS_BUDGET` | `32` | Reserved UID count and process-wide custom-checker concurrency bound (`1..256`); pool wait counts against the checker timeout |
| `RSCTF_AD_GAME_CONCURRENCY` | `4` | Maximum games whose round pipelines run concurrently (`1..16`) |
| `RSCTF_AD_FLAG_PUSH_CONCURRENCY` | `64` | Maximum concurrent managed/BYOC flag publications (`1..256`) |
| `RSCTF_AD_FLAG_PUSH_ATTEMPTS` | `3` | Bounded flag-publication attempts per service (`1..5`); attempts × timeout plus retry backoff must fit 6.5 seconds, preserving receipt-persistence time inside the seven-second phase |
| `RSCTF_AD_FLAG_PUSH_TIMEOUT_SECONDS` | `2` | Timeout for one publication attempt (`1..10`); startup rejects combinations that cannot fit the minimum 30-second tick |
| `RSCTF_AD_CHECKER_MEM_MB` | Internal default | Checker sandbox memory cap |

Flag-publication concurrency is a resource ceiling, not a guarantee that every
unresponsive service can consume a full timeout. At the defaults, the 6.15-second
work window can admit at most about 192 first attempts across three two-second admission waves if
none returns early. Services that never reach admission are recorded as
platform-attributed voids, while a started failed attempt is participant-attributed
Offline evidence. Each publication randomizes target order so database/service ID
order cannot repeatedly decide who reaches admission. Size concurrency only after
load-testing the container runtime; increasing it blindly can overload Docker.

For platform-managed A&D and KotH targets, `container.exposePort` is one numeric service
port for both TCP and UDP. The VPN owner admits only that exact target IP and port pair for
both protocols, including capture and crown-transition fences. Kubernetes creates matching
TCP and UDP Service ports and NetworkPolicy entries. Health and checker probes remain TCP;
a UDP-only challenge must also provide a small TCP health protocol on the declared port.

`allowEgress: true` is supported only by the Kubernetes container backend,
which creates a per-workload NetworkPolicy. The Docker backend rejects it for
A&D and KotH because its shared bridge cannot safely exclude peer workloads,
private networks, and metadata endpoints. Keep the legacy egress-network
variable only for configuration compatibility; it does not re-enable Docker
egress.

### Checker dependency preparation

An A&D or KotH checker may place `requirements.txt` beside its `run.py`. Each
entry must be a simple, exact PyPI pin such as `httpx==0.28.1` or
`pwntools==4.15.0`. Repository Bindings and the admin approval path reject URLs,
local paths, editable installs, pip options, and unpinned or ranged versions.
Accepted packages and their dependencies are installed with pip's wheel-only
mode into the immutable checker virtual environment under
`RSCTF_STORAGE_ROOT`; a missing compatible wheel fails preparation instead of
starting a source build. Blank lines and comments are allowed; the file is
limited to 16 KiB and 32 unique package names.

The rsctf process performing the repository scan or checker approval therefore
needs outbound HTTPS access to PyPI and its package file hosts. Package
installation occurs at this trusted administration boundary, before the
checker revision is published. Review the exact repository commit and all
dependency pins before starting it; direct pins constrain top-level drift but
do not establish package trust. Checker execution never runs pip, and its
existing runtime firewall remains limited to the one resolved challenge target
and TCP port. The generated HTTP A&D starter ZIP follows this contract and
includes an exact `httpx==0.28.1` checker requirement. Its `run.py` registers
focused health and current-flag functions with `@checker`, then calls
`run_ad_checker()` to attempt the whole suite in cryptographically shuffled
order. Registered order is not execution order; every function is attempted
once even when another reports a failure. The final priority is InternalError,
Offline, Mumble, then OK. The legacy `@ad_checker` single-function form remains
supported. The platform's outer hard timeout can still terminate an overlong
checker before its suite finishes.

The official rsctf image includes the Python venv and pip support used during
preparation. A custom rsctf runtime image must provide both as well.

Database work that crosses an external Git/container operation retains advisory
lock connections while it issues nested queries. A checker-bearing repository
scan can briefly retain checkout, game-control, checker-publication, and
challenge-definition guards while its model write needs a fifth connection. Let `R` be
`RSCTF_REPO_SCAN_CONCURRENCY` and `P` be
`RSCTF_PROVISIONING_CONCURRENCY`. The per-process deadlock-safe base pool floor is:

| Process mode | Base connections before API headroom |
| --- | ---: |
| One-shot `migrate` | `2` |
| `engine` | `5R + 2P + 3` |
| `web` | `5R + 2P + 13` |
| Non-VPN `control` | `5R + 2P + 6` |
| Active VPN-owning `control` | `5R + 2P + 9` |
| Non-VPN `network` | `5R + 2P + 4` |
| Active VPN-owning `network` | `5R + 2P + 7` |
| Non-VPN `all` | `5R + 2P + 18` |
| Active VPN-owning `all` | `5R + 2P + 21` |

The migration role uses only the pool's two baseline connections. A network
owner retains the network/BYOC lease, the traffic-capture lease, and an isolated
capture-heartbeat connection even without VPN, plus one progress connection.
The VPN allowance additionally covers its `LISTEN` connection and nested
kernel/allocation reconciliation.
Monolithic and web roles reserve eight connections for bounded roster and
account lifecycle operations, plus four for the independently bounded runtime
transition path; each can retain a lock while issuing nested work. The
all/development/control/engine suspicion reconciler reserves one fence plus one nested
checkout. At the defaults (`R=1`, `P=4`), these base floors are 16 connections
for engine, 26 for web, 19/22 for non-VPN/VPN control, 17/20 for network, 28
for development, and 31/34 for `all`.

Every API role that serves the managed KotH capability callback (`all`,
`development`, `web`, `control`, or `network`) must add at least one connection
above its base floor. rsctf admits capability lookups only against that extra
headroom, capped at 16 concurrent lookups, so an invalid-capability flood cannot
consume connections reserved for control and scoring work. The maintained
defaults provide all 16 slots where callbacks normally terminate: 50 for the
VPN `all` role and 38 for VPN `control`. A split web replica uses at least 27;
when a network role is the callback target, use 36 with VPN or 33 without VPN
to provide the full 16-slot admission budget. Keep further database capacity
for ordinary request bursts and deployment overlap.

Checker and flag work is bounded by the persisted round deadline. Evidence that
finishes at or after that deadline is excluded, and unresolved samples become
platform-attributed voids. Managed readiness runs before a due round is stored;
if scheduler or readiness work is late, the next round is re-anchored at its
durable preparation time. Elapsed flag windows are never replayed.

`GET /livez` checks process responsiveness without external I/O. `GET /healthz`
checks PostgreSQL, blob storage, and the selected cache backend. With no `RSCTF_REDIS_URL`, the
bounded local cache is an explicit single-process mode and remains ready. Once a
Redis URL is configured, rsctf never silently changes modes: `/healthz` returns
`503` during a Redis outage while the cache reconnects in the background. A probe
timeout caused by a short connection-pool queue may reuse a confirmed healthy
result for at most 15 seconds; explicit dependency errors fail immediately, and
timeouts cannot extend that grace window.

Split roles also publish a PostgreSQL presence heartbeat every five seconds;
peers older than roughly 15 seconds do not satisfy readiness. A `web` replica
requires both `(control or engine)` and `(control or network)`. An `engine`
requires `(control or network)` only when the integrated VPN is enabled.
`control` and `network` are self-contained gates. `all` and the one-shot
`migrate` role do not use topology heartbeats.

Signed-in browser sessions have a shared allowance of 150 requests per minute
for game metadata, challenge lists and details, participant updates, paged
solver lists, A&D state and the A&D scoreboard. All games and tabs share
that allowance. Other requests, including patch actions, use a separate
150-request window. Route-specific limits still apply. A solver list that
keeps failing temporarily retries about once a minute while visible and online.
Longer server retry delays take precedence. Delays over five minutes require
a manual retry.

The additional shared-source backstop is configured with
`RSCTF_AUTH_IP_BACKSTOP_PER_MINUTE` (default `120000`, valid
`12000..1000000`). `RSCTF_CREDENTIAL_IP_ADMISSION_PER_MINUTE` (default
`30000`, valid `3000..1000000`) bounds work from rotating invalid credentials
before signature or database verification. Login, recovery, registration, mail,
and OAuth-start limits remain strictly IP-scoped.

Managed Leaderboard KotH capability exchange has a separate source bucket,
`RSCTF_KOTH_CAPABILITY_IP_ADMISSION_PER_MINUTE` (default `6000`, valid
`3000..1000000`). The default bucket refills at the maintained 2,000-team
fixed-rate profile of 100 authentications/second and holds three complete waves.
Each API process derives up to 16 concurrent capability lookups from PostgreSQL
pool headroom above its role's deadlock-safe floor. At most 128 total lookup
requests may wait or run, and waiting for a database slot is limited to two
seconds. Work beyond either bound receives `429` with `Retry-After`. After a
capability is verified, the ordinary 150 requests/minute allowance is applied to
its canonical game, challenge, and participation. Reporter context and
observation traffic therefore keeps a separate rate-limit budget during a
shared-source login wave.
The Helm equivalent is `config.kothCapabilityIpAdmissionPerMinute`.

A&D submission is charged by distinct plausible flags, not HTTP requests. The
default permits four immediate maximum-size batches for one participation, then
refills at 10 flags/second. Repeating one flag in a batch costs one token. Keep
`RSCTF_AD_SUBMIT_BURST_FLAGS=400` in production; the upper bound exists for an
explicit isolated load campaign, not as a scoring or event-size setting.

## Kubernetes backend

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_K8S_NAMESPACE` | `rsctf-challenges` in code | Namespace for generated challenge resources; the Helm chart overrides this per release |
| `RSCTF_K8S_PUBLIC_ENTRY` | Pod node IP fallback | Address advertised for normal challenge NodePorts |
| `RSCTF_K8S_CHALLENGE_UID` | `10000` | Non-root UID/GID used in generated challenge Pods |
| `RSCTF_K8S_AD_SERVICE_CIDR` | Unset | Authoritative cluster Service CIDR; required on every non-migration Kubernetes-backend role for A&D/KotH provisioning and checker target isolation, even without VPN |
| `RSCTF_K8S_ISOLATED_POD_NETNS` | `false` | Explicit confirmation of an ordinary isolated Pod network namespace |
| `RSCTF_K8S_CONTROL_NAMESPACE` | Service-account namespace fallback | Namespace containing the rsctf control Pod |
| `RSCTF_K8S_CONTROL_POD_LABEL` | `app.kubernetes.io/name=rsctf` | `key=value` selector allowed to reach A&D services |
| `RSCTF_K8S_KOTH_REPORTER_POD_SELECTOR` | Unset | Comma-separated exact callback Service pod selector for managed KotH egress. It must include `app.kubernetes.io/name`, `app.kubernetes.io/instance`, and `app.kubernetes.io/component`; copying the Service's complete `.spec.selector` prevents a challenge from reaching unrelated rsctf roles. The control namespace, canonical selector, and resolver peers are part of the lifecycle routing revision, so changing any of them rotates the target credential and prevents crash-orphan adoption. The Helm chart derives this for `all`, `control`, and `network`; a split `engine` must set `kubernetes.kothReporterPodSelector` to the `network` Service selector. |
| `RSCTF_K8S_DNS_CIDRS` | Nameservers in `/etc/resolv.conf` | Comma-separated exact resolver IPs or host-prefix CIDRs admitted on TCP/UDP 53. This supports ordinary CoreDNS Service routing and NodeLocal DNSCache without assuming a single Pod label. Set `kubernetes.dnsCidrs` when rsctf runs outside the challenge cluster or uses a different resolver path. Broad resolver subnets and loopback addresses are rejected. |
| `RSCTF_K8S_AD_INGRESS_CIDRS` | Empty | Extra exact CIDRs allowed into A&D service policies |
| `RSCTF_K8S_ISOLATED_INGRESS_CIDRS` | Unset | Required for direct `Isolated` NodePorts; exact post-NAT source CIDRs admitted to the challenge port |
| `RSCTF_K8S_POD_CIDRS` | Unset | Required for direct `Isolated` NodePorts; all cluster Pod CIDRs, excluded from every admitted source block |

Use the Helm chart for the maintained ServiceAccount, Role, and network-policy configuration.

## SMTP

| Variable | Required together | Purpose |
| --- | --- | --- |
| `RSCTF_SMTP_HOST` | Yes | SMTP server hostname |
| `RSCTF_SMTP_PORT` | No | SMTP port; transport chooses a normal default when omitted |
| `RSCTF_MAIL_FROM` | Yes | From address |
| `RSCTF_SMTP_USER` | No | SMTP username |
| `RSCTF_SMTP_PASS` | With username/provider | SMTP password |

Recovery and bulk credential-delivery paths construct mail from these environment variables. Test mail from the deployed environment; similarly named values saved in Admin settings do not replace this startup configuration everywhere.

## Donations

The public supporter wall is optional and disabled by default. Configure it in
**Admin → Settings → Donations**. Trakteer is the first supported provider; the
provider selection is stored separately so later integrations do not change the
public API. Enabling the feature requires a provider API key. The key is write-only:
the admin API reports only whether one is configured, and it is never returned to
the browser.

The public `/api/donations` response contains only bounded, successful support
history: up to 10 aggregated leaderboard entries and 20 recent public messages.
Supporter email addresses, payment methods, order IDs, and the provider credential
are neither requested nor exposed. Provider responses are capped at 256 KiB and
200 rows. Successful projections are cached for five minutes, with a bounded stale
copy for provider outages, so public traffic does not fan out into one Trakteer
request per page view.

## Agent signatures

**Settings → Agent signatures** lists the traces that the
[agent-trace scanner](../organizers/games#ai-agent-traces) looks for in
uploaded solvers and writeups. Built-in signatures cover Claude Code (session
scratchpad path, commit trailers, project store), Codex (its home directory's
session, shell-snapshot and worktree folders), and Cursor (its project store);
each was checked against traces the tool leaves on a real machine. Switch a
built-in off to stop matching it.

Add up to 32 custom signatures with a key, a label shown in the cheat report,
and a regular expression searched for anywhere in the file. A pattern must
compile within size limits and must not match ordinary solver or writeup text,
such as a plain `/tmp/` path or `import os`. Changes apply to new uploads;
rescan an event to apply them to earlier files. Deleting a signature keeps the
evidence it already produced.

![Agent signatures settings with built-in signatures, their patterns, and examples](/screenshots/agent-signatures-settings.png)

## AI chat providers

Events that turn on [AI chat links](../organizers/games#ai-chat-links) accept a
share link only when it matches an enabled provider. Administrators manage the
list under **Admin → Settings → AI links** (`/api/admin/ai-chat-providers`).
The list is platform-wide and stored in PostgreSQL; changes apply to the next
link a player saves.

![AI chat providers settings with built-in switches, a custom provider, and its pattern](/screenshots/ai-chat-links-providers.png)

### Link normalization

Before matching, the server normalizes each submitted link:

- Surrounding whitespace is trimmed and the link must be an absolute `https`
  URL with a domain name as its host.
- A username or password is rejected. An explicit port is rejected unless it is
  the default `:443`, which the parser removes.
- The host is lowercased and the fragment (`#...`) is removed. The path and
  query string are kept as the URL parser serializes them.
- The normalized link may be at most 2048 characters.

A pattern is matched against the whole normalized link, as if it were written
`^(?:pattern)$`. Built-in providers are checked first in the order below, then
custom providers by key; the first enabled match records the provider key and
label with the link.

### Built-in providers

Built-in patterns ship with the release and cannot be edited or deleted. Each
ends with `(?:\?[!-~]*)?`, which also accepts an optional query string.

- `chatgpt` (ChatGPT): `https://(?:chatgpt\.com|chat\.openai\.com)/share/[A-Za-z0-9-]{8,128}(?:\?[!-~]*)?`
- `claude` (Claude): `https://claude\.ai/share/[A-Za-z0-9-]{8,128}(?:\?[!-~]*)?`
- `gemini` (Gemini): `https://(?:gemini\.google\.com/share|g\.co/gemini/share)/[A-Za-z0-9_-]{6,128}(?:\?[!-~]*)?`
- `grok` (Grok): `https://grok\.com/share/[A-Za-z0-9_-]{8,160}(?:\?[!-~]*)?`
- `deepseek` (DeepSeek): `https://chat\.deepseek\.com/share/[A-Za-z0-9_-]{6,128}(?:\?[!-~]*)?`
- `perplexity` (Perplexity): `https://(?:www\.)?perplexity\.ai/search/[A-Za-z0-9._~%-]{6,256}(?:\?[!-~]*)?`
- `kimi` (Kimi): `https://(?:www\.)?kimi\.com/share/[A-Za-z0-9_-]{6,128}(?:\?[!-~]*)?`
- `huggingchat` (HuggingChat): `https://(?:hf\.co|huggingface\.co)/chat/r/[A-Za-z0-9_-]{4,64}(?:\?[!-~]*)?`

Every built-in is enabled until an administrator switches it off.

### Enable and disable

Switching a provider off rejects new links that match only that provider. Links
already saved are kept: players and monitors still see them, marked as no
longer accepted, and the monitor list keeps the provider label that was
recorded when the link was saved. A team that edits its links must remove or
replace a blocked link before it can save again. Switching the provider back on
clears the marker. Deleting a custom provider has the same effect on saved
links as switching it off.

### Custom providers

Add a provider when a service you want to accept is not built in. The rules are:

- **Key:** 1 to 40 characters, lowercase letters, digits, and hyphens, starting
  with a letter or digit. It cannot reuse a built-in key and cannot be changed
  later; saving an existing key updates that provider.
- **Label:** 1 to 64 characters, shown to players and monitors.
- **Pattern:** 1 to 512 characters. It must start with the literal `https://`,
  optionally followed by `(?:www\.)?`, then an escaped literal host such as
  `chat\.example\.com` and a `/`. This ties each provider to one site and
  rules out catch-all patterns. Do not add `^` or `$`; the server anchors the
  pattern itself.
- **Syntax:** use only syntax that both the Rust `regex` crate and a
  JavaScript `u` regular expression accept, because the browser uses the same
  pattern for live feedback. Lookaround and backreferences are rejected. Do not
  use inline flags such as `(?i)`: the server accepts them, but the browser's
  live check cannot compile them.
- At most 32 custom providers can exist.

Write the pattern against the normalized form: lowercase host, no fragment, no
port. Add `(?:\?[!-~]*)?` at the end if links from that provider can carry a
query string.

The following patterns are ready to paste for providers whose share-link format
could not be verified when this release shipped. Verify each one against a real
share link before enabling it:

| Label | Suggested key | Pattern |
| --- | --- | --- |
| Microsoft Copilot | `copilot` | `https://copilot\.microsoft\.com/shares/[A-Za-z0-9_-]{6,128}` |
| Poe | `poe` | `https://poe\.com/s/[A-Za-z0-9_-]{6,64}` |
| Qwen | `qwen` | `https://chat\.qwen\.ai/s/[A-Za-z0-9_-]{6,128}` |
| Mistral | `mistral` | `https://chat\.mistral\.ai/chat/[A-Za-z0-9-]{8,64}` |

The server never fetches a share link, so a matching pattern proves only the
link's shape, not that the chat exists or is public.

## OAuth

Set a client ID and secret for each enabled provider:

```dotenv
RSCTF_GOOGLE_CLIENT_ID=
RSCTF_GOOGLE_CLIENT_SECRET=
RSCTF_DISCORD_CLIENT_ID=
RSCTF_DISCORD_CLIENT_SECRET=
```

The callbacks are `/api/oauth/google/callback` and `/api/oauth/discord/callback`
on `RSCTF_PUBLIC_URL`; register the matching URI with each provider. Credentials
saved under **Admin → Settings → OAuth** take effect immediately and override
these environment fallbacks. Persisting an empty client ID disables that
provider. Provider endpoint override variables exist for enterprise/testing,
but most deployments should use the defaults.

## CAPTCHA

The live CAPTCHA provider is selected through the platform's stored account policy. Provider-specific environment variables include:

| Variable | Purpose |
| --- | --- |
| `RSCTF_CAPTCHA_PROVIDER` | `none`, Turnstile, or hashcash/proof-of-work mode supported by the server |
| `RSCTF_TURNSTILE_SECRET` | Cloudflare Turnstile secret |
| `RSCTF_HASHPOW_DIFFICULTY` | Proof-of-work difficulty |

Test registration after changing CAPTCHA configuration. A mismatch can lock out all new users while leaving administrator sessions unaffected.
