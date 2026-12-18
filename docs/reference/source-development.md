# Source development

The source-development stack provides a fast feedback loop without publishing a
Git branch or building a release image. It is deliberately separate from every
installed or production RSCTF instance.

For frontend work, follow the [UI/UX standard](./ui-ux) for shared controls,
theme tokens, interaction behavior and accessibility checks.

## Start the development stack

Install Docker, Rust, Node.js 22 or later, and pnpm. From the repository root,
run:

```sh
node scripts/dev.mjs
```

By default, the runner uses preview mode. It

- starts PostgreSQL and Redis in the dedicated `rsctf-source-dev` Compose project;
- binds services to loopback by default;
- generates stable local-only secrets under the ignored `.rsctf-dev/` directory;
- builds the Rust API through the shared bounded Cargo target, then restarts it after
  a locally batched backend change;
- runs Vite with hot module replacement for changes under `web/src/`,
- runs the real suspicion reconciler for anti-cheat development; and
- disables round scheduling, checker execution, container provisioning, packet
  capture, and the event VPN.

Open `http://localhost:63000`. The terminal prints the first-admin bootstrap
token. You can print it again without starting the services:

```sh
node scripts/dev.mjs --token
```

The first Rust build can take several minutes. Later rebuilds reuse the same bounded
Cargo target and compiler cache as other worktrees, and source changes are debounced
into local batches. PostgreSQL, Redis, uploaded development files, and generated
secrets persist across source-process restarts.

## Run scheduled events with hot reload

The default `preview` mode leaves the round engine off. On Linux, use a dedicated
local Docker daemon for scheduled events. The source runner builds the runtime
image and mounts the debug binary into a container so the checker firewall
uses its own network namespace. The first build downloads Ubuntu packages.

```sh
RSCTF_DEV_RUNTIME=docker node scripts/dev.mjs
```

For a supervised runner, set `RSCTF_DEV_RUNTIME=docker` in its startup
environment and restart the runner. Check that `DOCKER_HOST` points to the
development daemon. At startup, rsctf creates or verifies its isolated
`rsctf-source-dev-ad` bridge. Set `RSCTF_DEV_AD_CIDR` before first use if
the default `10.13.41.0/24` overlaps another network.
Keep `.rsctf-dev` private (mode `0700`). The runner grants directory traversal
on the path to prepared checker revisions so the isolated checker users can
reach them. If the existing checker environments use Python 3.14, set
`RSCTF_DEV_CHECKER_PYTHON=3.14` to use the matching runtime. The default is 3.12.
Keep only one scheduler for this development stack.

This mode uses the combined `all` role, preserves the isolated development
data and hot reload, and enables provisioning and checker execution for
scheduled events, including events already in progress. Docker mode requires
the player WireGuard hub to start. Traffic capture stays off. In **A&D · KotH Ops**, verify that rounds advance
and services receive checks. [Official scoring](../players/attack-defense.md)
also requires at least two accepted teams and a complete service and checker roster.

For remote play, set `RSCTF_DEV_PUBLIC_URL` to the server's private IPv4
origin. WireGuard uses that address on UDP 51821. With a DNS name or a
separate web gateway, set `RSCTF_DEV_VPN_BIND_IP` to the server's private
IPv4 address. Players must be able to reach it directly. Set
`RSCTF_DEV_VPN_PORT` if you need another UDP port. Localhost binds to
`127.0.0.1` for local testing.

Players can download their personal profile in **Toolkit → VPN config**.
Keep `.rsctf-dev/secrets.json` with the development data so profiles survive
restarts. Requiring VPN proof for website access is a separate event setting.

## Develop on a remote machine

Vite and the API stay loopback-only. Forward the frontend port through SSH:

```sh
ssh -L 63000:127.0.0.1:63000 user@development-host
```

Then open `http://localhost:63000` on your workstation. Vite proxies API,
asset, and WebSocket requests to the local Rust process, so the browser needs
only that one tunnel. Do not point this workflow at production PostgreSQL,
Redis, storage, secrets, or a production API.

## Review honeypot activity behind a private relay

Keep Vite on loopback. A TCP relay cannot pass the original client address
to the application. For masked IP hints, use an HTTP relay that overwrites
`X-Rsctf-Client-IP` with the socket peer on every request. Set
`RSCTF_DEV_HONEYPOT_PROXY_IP` to the single immediate peer seen by the
backend, which can be the Docker bridge gateway. Restart the development
runner. Leave this setting unset if the relay cannot supply a trusted address.
It applies only to honeypot telemetry.

Under **Monitoring → Cheat Detection → Honeypot Activity**, select
**Investigate**. A session-only visit shows the signed-in account for
context. It cannot establish who initiated the visit. Team names show
current memberships of verified accounts and do not attribute hits to a team.

## Enroll a development worker on a private network

HTTPS is the default for remote installers. To opt into HTTP for development,
use an isolated network you trust to protect the browser, installer and
one-time token. HTTP provides no encryption or server authentication. A
private IP address alone does not protect the connection.

For example, with a private reverse proxy on port 8181 and a worker listener
on port 12000, start the runner with these settings:

```sh
export RSCTF_DEV_PUBLIC_URL=http://192.168.70.5:8181
export RSCTF_WORKER_ALLOW_HTTP=true
export RSCTF_WORKER_TRUSTED_CIDRS=192.168.70.0/24,10.22.5.0/24
export RSCTF_WORKER_PUBLIC_ENDPOINT=192.168.70.5:12000
node scripts/dev.mjs
```

In Docker mode, set [`RSCTF_NETWORK_IPS`](configuration.md#player-vpn-and-worker-addresses)
to list additional local private IPs. The runner publishes the VPN port on
each address. With private worker enrollment enabled it also publishes the
worker port and requires every address to be in `RSCTF_WORKER_TRUSTED_CIDRS`.
Configure a web listener and a worker certificate with matching IP entries
before starting the runner. Rootless Docker needs `rootlessctl` and the
RootlessKit socket at `$XDG_RUNTIME_DIR/dockerd-rootless/api.sock`. Check
`./rsctf status` for each HTTP and worker listener after startup.

- Bind the private proxy to the local IPv4 address in the public URL and
  forward to Vite. Restrict ingress at the proxy or firewall to trusted peers.
  The proxy can hide client addresses from the application.
- Use canonical IPv4 networks inside RFC 1918 or the shared address range
  `100.64.0.0/10`. Both the server and the source address selected by the
  worker's route must be in the list. The listener uses the server IP and
  a separate TCP port. No interface name is required.
- Put a dedicated development CA and server certificate in
  `~/.config/rsctf-dev/worker-pki/` as `worker-ca.crt`, `worker-ca.key`,
  `worker-server.crt`, and `worker-server.key`. Restrict private keys to the
  service account. Include the server IP in the certificate's IP SAN.
- Restart the runner after changing configuration or bootstrap scripts.
  In **Admin → Workers**, choose **Add worker**. Run the command on a
  dedicated worker with curl and the usual worker prerequisites. Linux also
  needs the `ip` command. Enter the token only at the prompt.

The installer checks the download against the digest supplied by the page.
The agent uses mutual TLS after enrollment. Container provisioning and round
scheduling stay disabled in this development mode.

## Operations and overrides

The runner records local services in `.rsctf/installation.json` on startup.
Set `RSCTF_DEV_SYSTEMD_UNIT` in the runner's environment when a systemd
service supervises it. The default scope is `user`. Set
`RSCTF_DEV_SYSTEMD_SCOPE=system` for a system unit. For rootless Docker,
set `DOCKER_HOST` to the local Unix socket used to start the dependencies.

To register an existing development session, run the first command below
once with the same environment as the runner. It records settings without
starting or stopping services. Subsequent commands work from a fresh shell.

```sh
node scripts/dev.mjs --write-manifest
./rsctf status
./rsctf doctor
./rsctf logs postgres --tail 20
```

With a configured supervisor, `./rsctf logs` reads the application journal
and `./rsctf restart` restarts the app service. Interactive sessions keep
application logs in their terminal. Use [service profiles](../deploy/operations#installation-manifests)
to manage additional layouts. Keep separate checkouts for guided and source
installations.

To inspect or stop only the development dependencies in the runner's environment, use

```sh
node scripts/dev.mjs --status
node scripts/dev.mjs --down
```

`--down` stops only the development dependency containers and preserves their
named database volume. The source processes stop with `Ctrl+C`; dependencies
remain warm for the next run.

These optional variables change loopback ports when the defaults conflict:

| Variable                  |                        Default |
| ------------------------- | -----------------------------: |
| `RSCTF_DEV_BACKEND_PORT`  |                        `18080` |
| `RSCTF_DEV_FRONTEND_PORT` |                        `63000` |
| `RSCTF_DEV_DB_PORT`       |                        `55432` |
| `RSCTF_DEV_REDIS_PORT`    |                        `56379` |
| `RSCTF_DEV_RUST_LOG`      | `rsctf=debug,tower_http=debug` |

### Audited Playtest ZIP access

On a disposable Docker development event, set `RSCTF_DEV_PLAYTEST_SCOPE`
to `gameId:teamId:adminUsername:challengeId,challengeId,challengeId` before
starting the launcher. Specify one to three hosted ZIP challenges. Leave the
variable unset for normal play. The route requires a debug build and the
`rsctf_dev` database. The named administrator must captain the accepted team
named **Playtest** and be able to open the challenge.

Select **Unlock for Playtest** in the challenge. Each successful request writes
a **DevPlaytestUnlock** entry to the admin logs in the same transaction as the
team grant. This grants the normal team ZIP capabilities without awarding
points. Where starter downloads are permitted, **Create test ZIP from starter**
adds a non-executable `playtest-qa.txt` under the editable directory or at the
archive root. Check that it is the only change before saving the revision.
Deployment and rollback replace the running service and can affect live checks.

Removing the variable and restarting disables new grants. Existing team
unlocks remain in the development event. Keep playtest data out of real events.

### Public development URL

Set `RSCTF_DEV_PUBLIC_URL` only when a trusted local reverse proxy supplies a
canonical HTTP(S) origin. Prefer SSH forwarding for ordinary remote work.

For a temporary HTTPS review hostname routed by the host's existing Traefik
network, bind Vite only to that Docker bridge and start the opt-in gateway:

```sh
RSCTF_DEV_PUBLIC_URL=https://dev.1pc.tf \
RSCTF_DEV_FRONTEND_HOST=172.1.0.1 \
node scripts/dev.mjs --public
```

The gateway publishes no host port; Traefik is the only public entry point.
Use the actual address assigned to the `traefik` bridge on the development
host. Never use `0.0.0.0` or point this stack at production secrets/services.

### Upload deadlines at the public proxy

Configure the external Traefik HTTPS entry point with this static argument:

```text
--entrypoints.websecure.transport.respondingtimeouts.readtimeout=330s
```

Traefik's default 60-second request-body deadline can cut off a valid writeup
upload before RSCTF's 300-second body deadline, producing a 502 through the
development gateway. The 330-second ingress deadline lets RSCTF enforce its
own bound and return an application error first. Keep the 20 MiB writeup limit,
shared upload-memory admission, authentication, and event deadline checks;
do not disable timeouts or add whole-body buffering at the proxy.

This is a static entry-point setting, not a router label. Validate the external
proxy's Compose configuration and recreate only that proxy using its existing
immutable image digest. A shared-proxy restart can briefly interrupt connections
on its other hostnames; do not restart the API, databases, VPN, or challenges.

Run the opt-in Linux/Docker regression with a locally available Traefik digest:

```sh
RSCTF_TEST_TRAEFIK_IMAGE='traefik@sha256:<installed-digest>' \
  node --test tests/load/test/ingress-upload-timeout.test.mjs
```

It sends two paced 5.3 MB uploads to isolated loopback fixture ports: the default
deadline must fail at about 60 seconds, while the configured deadline must accept
the complete body after 70 seconds. It does not submit a player's writeup.

The standard source runner intentionally disables container provisioning. A
Docker backend applies the configured writable-layer limit when the daemon and
backing filesystem support it. On an incompatible host (for example overlay2
on ext4), challenges run without a writable-layer quota and settings show a
warning. Monitor free disk space. Set `RSCTF_DOCKER_ALLOW_UNBOUNDED_STORAGE=false`
to require quotas explicitly. Supported hosts still apply limits automatically;
existing running containers remain available.

This stack is for debugging and review. A production deployment must still be
built by the release workflow and rolled out by immutable image digest.

## Exercise the full Docker and VPN runtime locally

Use `compose.dev.yml` when a change must exercise container provisioning, A&D,
KotH, or the event VPN. It reuses the isolated development PostgreSQL and Redis,
but runs the shared locally linked Rust binary inside a stable development
runtime image. A backend-only source change therefore needs no release image:

```sh
scripts/bounded-cargo.sh build --locked
docker compose -f compose.dev.yml up --detach --build --wait
```

Create `.rsctf-dev/runtime.container.env` first with the deployment-specific
RSCTF settings and secrets required by the feature under test. Keep it mode
`0600`; `.rsctf-dev/` is ignored and must never be committed. The dedicated A&D
network must also exist with the configured service subnet. For the standard
development subnet:

```sh
docker network inspect rsctf-source-dev-ad >/dev/null 2>&1 || \
  docker network create --subnet 10.13.41.0/24 rsctf-source-dev-ad
```

After a Rust edit, rebuild and restart only the backend:

```sh
scripts/bounded-cargo.sh build --locked
docker compose -f compose.dev.yml restart backend
node scripts/check-event-vpn.mjs rsctf-source-dev-backend-1 rsctf-source-dev-event-vpn-dns-1
```

VPN DNS shares the backend's network namespace. After **replacing** the backend
container (including a backend-only `up --no-deps`), recreate its DNS companion
and run the check above:

```sh
docker compose -f compose.dev.yml up -d --no-deps --force-recreate --pull never event-vpn-dns
```

The check requires host `nsenter` and `dig`; it verifies namespace identity and
private/public-name answers over UDP and TCP. A running DNS process in an old
namespace is not healthy. The VPN profile sets the system DNS server, so this
failure can affect ordinary browsing even though internet traffic is split-tunneled.
Do not publish port 53 or remove VPN firewall rules to work around it.

The stack keeps `rsctf-koth-reporter` on a stable private address and proxies
managed KotH callbacks to the backend over the Compose default network. This
lets backend rebuilds continue without sending target evidence through public
DNS or ingress. Keep `RSCTF_DEV_KOTH_REPORTER_IP` inside the A&D service subnet
and outside the addresses assigned to challenge containers.

The binary directory, files directory, API/SSH/VPN ports, and backend A&D
address can be overridden with `RSCTF_DEV_BINARY_DIR`,
`RSCTF_DEV_STORAGE_DIR`, `RSCTF_DEV_BACKEND_PORT`, `RSCTF_DEV_SSH_PORT`,
`RSCTF_DEV_VPN_PORT`, `RSCTF_DEV_AD_BACKEND_IP`, and
`RSCTF_DEV_KOTH_REPORTER_IP`. Do not use this full-runtime profile with
production databases, secrets, storage, or networks.
