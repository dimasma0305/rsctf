# Docker deployment

The guided installer is the easiest path:

```bash
./scripts/install.sh
```

It creates `deploy/.env`, validates the complete Compose configuration, pulls
the published full-stack image, starts the stack, and waits for `/healthz`. The
first account becomes the active administrator only when registration supplies
the setup token. Docker generates and persists it automatically, shows it in
startup logs, and deletes it when the first administrator registers. The
installer shows these startup instructions after the application is healthy.

You do not need Git or a source checkout. The bootstrap resolves only a strict
`vX.Y.Z` release, verifies the coherent deployment archive against its checksum
and GitHub artifact attestation, and uses the matching immutable server image
digest. The [one-line installation command](../docs/reference/installer.md#one-line-installation)
downloads the installer over HTTPS; the same guide also includes a manual
procedure to verify the installer before executing it. A suitable temporary
GitHub CLI is downloaded and checksum-checked when needed. Pin a release with `--ref vX.Y.Z`; the
explicit `--skip-attestation` option is a warned checksum-only escape hatch for
controlled recovery or development. A trusted source checkout can still run
`./scripts/install.sh` directly and use its existing local deployment files.

To see the first-start setup URL and token again, run from the deployment directory:

```bash
docker compose logs rsctf
```

For a configuration-only run that does not start containers:

```bash
./scripts/install.sh --configure-only
```

After installation, status and logs are read from this directory:

```bash
cd deploy
docker compose ps
docker compose logs -f rsctf
docker compose down
```

An application upgrade is a maintenance cutover, not a plain `compose up`.
Back up PostgreSQL and the files volume, resolve the reviewed release to one
immutable digest, record the same value in `deploy/.env`, and use the helper
shipped in this bundle:

```bash
cd deploy
export RSCTF_IMAGE=ghcr.io/dimasma0305/rsctf@sha256:<verified-release-digest>
docker compose pull
../scripts/compose-maintenance-cutover.sh \
  --project-name "${COMPOSE_PROJECT_NAME:-rsctf}" \
  --project-directory "$PWD" \
  --env-file .env \
  --image "$RSCTF_IMAGE"
```

The helper stops and verifies every old runtime before migration and starts the
new digest only after migration succeeds. A failure deliberately leaves the old
containers stopped and preserves replica counts for a safe retry. Do not start
an old image against the migrated database; restoring the pre-cutover database
and files together is the rollback path.

Container logs are bounded by `RSCTF_DOCKER_LOG_MAX_SIZE` (default `20m`) and
`RSCTF_DOCKER_LOG_MAX_FILES` (default `5`). The rsctf application services,
the proxy firewall, Caddy, and the event DNS forwarder use Docker's `local`
logging driver, which keeps compressed bounded files that the daemon never has
to re-parse as JSON for a `docker logs` client. PostgreSQL and Redis
deliberately keep the `json-file` driver: Docker cannot change the logging
driver of an existing container, so switching them would force the database
container to be recreated during an application-only rollout. Change their
driver only in a planned maintenance window that already recreates them.

`COMPOSE_FILE` in `.env` automatically selects the requested features:

- `compose.yml` is the safe base: rsctf, PostgreSQL 18, and bounded Redis.
  Its `all` role drops Docker's default capability set and adds only the
  checker identity/cleanup capabilities, `NET_ADMIN` for exact per-run egress
  rules, but not `NET_RAW`. Startup and checker execution fail closed if
  required isolation is absent. The host kernel must expose Landlock ABI v3 as
  an active LSM and support seccomp filters; startup proves the real child
  confinement path before readiness.
- `compose.capture.yml` opts an all-in-one process into packet capture and
  grants it `NET_RAW`; add it last. A split deployment uses
  `compose.roles.capture.yml` instead so only the singleton control owner gains
  that capability. Capture remains disabled when neither overlay is selected.
- `compose.docker.yml` enables dynamic challenge containers by mounting the
  Docker socket. Treat this as host-root access and use a dedicated host.
- `compose.caddy.yml` adds Caddy with automatic HTTPS. DNS must point at the
  server and inbound TCP 80/443 plus UDP 443 must be open.
- `compose.ad-vpn.yml` adds the Docker backend, isolated A&D service network,
  WireGuard hub, and SSH bastion. It requires `/dev/net/tun`, `NET_ADMIN`,
  `NET_RAW` for the iptables ipset matcher, and inbound UDP 51820/TCP 2222 by
  default. Docker A&D/KotH workloads must keep `allowEgress: false`; rsctf
  rejects `true` because a shared bridge cannot safely isolate outbound access.
  Use the Kubernetes backend with per-workload NetworkPolicy when egress is a
  challenge requirement.
  Both VPN overlays include a private reporter proxy for managed KotH targets.
  It exposes only health, capability authentication and authenticated reporter
  context/observation routes. A dedicated internal uplink keeps the VPN owner's
  input firewall closed. Only the proxy's stable uplink `/32` is trusted for
  forwarded target identity, so targets retain independent rate-limit budgets.
  Reserve `RSCTF_KOTH_REPORTER_IP` (default `10.13.40.254`) inside the services
  subnet; change it alongside a custom `RSCTF_AD_VPN_SERVICES_CIDR`. Do not point
  `RSCTF_KOTH_REPORTER_BASE_URL` directly at the VPN owner on the services network.
  The uplink defaults to `172.31.251.0/24` with proxy address `172.31.251.254`;
  set `RSCTF_KOTH_REPORTER_UPSTREAM_SUBNET` and `RSCTF_KOTH_REPORTER_UPSTREAM_IP`
  together if that range is already in use. Apply the VPN overlay after the
  public Caddy overlay so both trusted proxy addresses are retained.
- `compose.event-vpn-ingress.yml` adds split-horizon DNS and a private HTTPS
  path for the same `RSCTF_DOMAIN`. Merge it after `compose.caddy.yml` and
  `compose.ad-vpn.yml` on an all-in-one deployment. VPN profiles then resolve
  the ordinary event hostname to Caddy inside the tunnel, so browser polling
  and `ad_...` automation tokens arrive from the caller's exact personal peer.
  The overlay opens only DNS on the WireGuard hub and HTTPS to the private
  Caddy address; PostgreSQL, Redis, the application port, and other service
  addresses remain unreachable. `RSCTF_EVENT_VPN_HUB_ADDRESS` must be the first
  usable address of `RSCTF_AD_VPN_CLIENT_CIDR`; the backend and ingress IPs must
  be unused hosts in `RSCTF_AD_VPN_SERVICES_CIDR`. Existing participants must
  download the refreshed VPN profile once to receive the private resolver.
  The overlay is optional for browser use of a VPN-gated event: API reads carry
  the short-lived proof header, and challenge attachment downloads first mint a
  path-scoped, `HttpOnly` download grant cookie from that proof
  (`POST /api/game/{id}/assets/{hash}/grant`), so they no longer require the
  request to arrive from the tunnel-internal address. The asset route still
  enforces membership, division, challenge state, and the live peer, generation,
  and policy revision named by the grant.
- `compose.proxy-links.yml` is an optional two-slot Docker pilot for the
  combined role. It requires unused private subnets, isolated gateway mode,
  deterministic interface names and volume-free Jeopardy images.
  [Isolated proxy links](../docs/deploy/scaling.md#isolated-docker-proxy-links)
  give each instance a dedicated internal network with no published host
  port. The writable container layer lasts only until instance replacement.
  Keep the normal Docker overlay. Drain instances before removing links.
- `compose.roles.yml` changes the public service to the `web` role and adds one
  checker-owning `control` owner. `web` keeps no Linux capabilities; `control`
  receives the same narrow checker/network set as `all`; the A&D VPN or capture
  companion grants `NET_RAW` only to this singleton owner. It also requires an
  explicit `RSCTF_IMAGE`; pin a reviewed digest so every
  role executes the exact same build. Its
  `compose.roles.docker.yml` and
  `compose.roles.ad-vpn.yml` companions are manual advanced scaling options;
  read `docs/deploy/scaling.md` before using them.
- [Socket-free web](../docs/deploy/scaling.md#socket-free-web) is an opt-in
  split Docker arrangement. Use `compose.roles.runtime.yml` last with Caddy to
  keep lifecycle requests and the Docker socket on the control owner.
- `compose.workers.yml` enables the raw mTLS worker listener on a normal
  all-in-one deployment. In a split deployment, use
  `compose.roles.workers.yml` instead so only the singleton control owner gets
  port 9443 and the worker CA key. See `docs/deploy/workers.md`; this listener
  must use direct TCP or TLS passthrough, never HTTP TLS termination. The
  default `RSCTF_WORKER_LOCAL_BACKEND=none` is pure remote mode. To retain
  local Docker A&D/KotH, merge the Docker overlay first and the worker overlay
  after it, then select `RSCTF_WORKER_LOCAL_BACKEND=docker`. Add
  `compose.capture.yml` last only when local packet capture is required. This
  ordering keeps Jeopardy on workers while the earlier overlays provide the
  root-owned Docker socket and the final optional overlay couples capture to
  `NET_RAW`. This hybrid is currently all-in-one only and may also merge
  `compose.ad-vpn.yml`. Split worker deployments must remain
  pure remote: local lifecycle and VPN policy requests are not yet delegated
  from web to the singleton owner, and granting every web replica a Docker
  socket would violate the security boundary.

Persistent data lives in the `postgres_data` and `files_data` Docker volumes.
Back up both. Redis is intentionally non-persistent and capped at 256 MB.
Every long-running Compose service also uses bounded Docker JSON logs
(`RSCTF_DOCKER_LOG_MAX_SIZE`, five files by default) so an event cannot consume
the host filesystem with unbounded container output.

The managed database uses PostgreSQL 18's versioned data directory. Changing an
existing PostgreSQL 16/17 installation to this Compose file is a major-version
upgrade, not an in-place image update: restore a logical dump into a fresh
`postgres_data` volume, or use PostgreSQL's `pg_upgrade` procedure. Pointing the
PostgreSQL 18 process at an older data directory is unsupported.
