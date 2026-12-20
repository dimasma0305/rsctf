# Private workers

RSCTF workers run challenge containers on Docker hosts that cannot accept
inbound Internet connections. The native agent opens long-lived, mutually
authenticated TLS 1.3 connections to the singleton RSCTF network owner. Linux
and native Windows-container workers need only outbound connectivity; neither
needs a public IP, port forward, VPN, or shared private network with the server.

Workers are trusted infrastructure, not team-owned BYOC agents. The agent's
Docker socket access (normally through membership in the host's `docker` group)
is host-root-equivalent: compromise of the agent can become compromise of the
entire Docker host despite service or container hardening. Every production
worker must therefore be a dedicated event host or VM with no unrelated
workloads or secrets. Never expose the Docker Unix socket or Docker TCP API to
RSCTF or the Internet.

## Supported runtime and topology

The worker agent manages Linux containers on Linux Docker Engine and Windows
containers on native Windows Docker Engine. Tagged releases publish static
Linux binaries for AMD64/ARM64 and a Windows AMD64 executable. Linux workloads
use an internal bridge. Windows workloads use a per-workload NAT network with
no external DNS upstream and a fail-closed HCN endpoint ACL: only the workload
subnet is allowed, then all other outbound IPv4 destinations are denied. The
agent reads the policy back before starting a container. Windows also requires
`windowsfilter` writable-layer limits and Hyper-V container isolation. Docker
Desktop Linux-container mode is not a native Windows runtime; it uses the Linux
worker in Docker-supervised mode inside Docker's Linux VM. The RSCTF server itself
may run as a single binary under Docker Compose or Kubernetes, but the worker
agent does **not** schedule Kubernetes Pods or use the Kubernetes API.
One agent represents one Docker daemon. If the agent is containerized, it must
still run beside a Docker-capable host with deliberate access to that daemon.
The one-line Linux bootstrap selects a native systemd service when available
and a hardened Docker-supervised container otherwise. When Docker is installed
but stopped, the bootstrap enables and starts `docker.service` through systemd
or OpenRC when available; it also supports immediate startup through compatible
SysV `service` and runit managers. It waits up to 30 seconds for `docker info`
to succeed before downloading or enrolling the worker.

A Jeopardy workload can contain multiple services. Explicitly stateless Jeopardy
services can have multiple replicas. Hosted Attack/Defense (A&D) runs one
service and one replica per team on a trusted Linux worker. Players reach their
service through the event VPN and use the Toolkit to patch it. See the
[worker requirements](#current-limitations) before selecting a worker.

For an all-in-one installation, `RSCTF_CONTAINER_BACKEND=worker` with
`RSCTF_WORKER_LOCAL_BACKEND=docker` or `kubernetes` keeps a local runtime for
A&D and KoTH. In a Docker hybrid, the organizer can place an individual hosted
A&D challenge on a worker by selecting its worker-scoped starter image. The
default `RSCTF_WORKER_LOCAL_BACKEND=none` selects pure remote mode. Helm
requires an all-in-one hybrid for its VPN configuration. Split worker roles
require pure remote operation. The Linux worker integration test exercises
private player routing with a single network owner.

Remote workloads always use RSCTF's authenticated proxy. Worker addresses and
Docker host ports are never returned to players. A repository digest is
portable between compatible workers; a worker-local image is pinned to one
exact machine.

## Create the private worker PKI

Use a dedicated CA that signs only worker-plane identities. The TLS server
certificate must be signed by this CA and include `RSCTF_WORKER_SERVER_NAME` in
its Subject Alternative Name. The following example creates an ECDSA CA and a
server certificate for `workers.ctf.example.com`; adjust the DNS name before
running it.

```bash
mkdir -p worker-secrets
chmod 700 worker-secrets

openssl genpkey -algorithm EC \
  -pkeyopt ec_paramgen_curve:P-256 \
  -out worker-secrets/worker-ca.key
openssl req -x509 -new -sha256 -days 3650 \
  -key worker-secrets/worker-ca.key \
  -subj '/CN=RSCTF worker CA' \
  -addext 'basicConstraints=critical,CA:TRUE' \
  -addext 'keyUsage=critical,keyCertSign,cRLSign' \
  -out worker-secrets/worker-ca.crt

openssl genpkey -algorithm EC \
  -pkeyopt ec_paramgen_curve:P-256 \
  -out worker-secrets/worker-server.key
openssl req -new -sha256 \
  -key worker-secrets/worker-server.key \
  -subj '/CN=workers.ctf.example.com' \
  -out worker-secrets/worker-server.csr
printf '%s\n' \
  'basicConstraints=critical,CA:FALSE' \
  'keyUsage=critical,digitalSignature,keyEncipherment' \
  'extendedKeyUsage=serverAuth' \
  'subjectAltName=DNS:workers.ctf.example.com' \
  > worker-secrets/worker-server.ext
openssl x509 -req -sha256 -days 397 \
  -in worker-secrets/worker-server.csr \
  -CA worker-secrets/worker-ca.crt \
  -CAkey worker-secrets/worker-ca.key \
  -CAcreateserial \
  -extfile worker-secrets/worker-server.ext \
  -out worker-secrets/worker-server.crt
rm worker-secrets/worker-server.csr worker-secrets/worker-server.ext
chmod 600 worker-secrets/*.key
```

Use `subjectAltName=IP:203.0.113.10` when workers connect by IP and set the
server name to that IP. Keep the CA key offline when the worker plane is not in
use and readable only by the singleton RSCTF network owner while it is active.

## Docker Compose server

The optional overlay mounts all four PKI files read-only, selects the durable
worker backend, defaults to a pure remote mode with control-host packet capture
disabled, and publishes raw TCP port 9443.

Set these values in `deploy/.env` (host paths are relative to `deploy/`):

```dotenv
RSCTF_WORKER_PUBLIC_ENDPOINT=workers.ctf.example.com:9443
RSCTF_WORKER_SERVER_NAME=workers.ctf.example.com
RSCTF_WORKER_BIND_IP=0.0.0.0
RSCTF_WORKER_PORT=9443
RSCTF_WORKER_LOCAL_BACKEND=none
RSCTF_WORKER_DEFAULT_OS=linux
RSCTF_WORKER_DEFAULT_ARCH=amd64
RSCTF_WORKER_CA_CERT_HOST=./worker-secrets/worker-ca.crt
RSCTF_WORKER_CA_KEY_HOST=./worker-secrets/worker-ca.key
RSCTF_WORKER_SERVER_CERT_HOST=./worker-secrets/worker-server.crt
RSCTF_WORKER_SERVER_KEY_HOST=./worker-secrets/worker-server.key
```

For the normal all-in-one deployment:

```dotenv
COMPOSE_FILE=compose.yml:compose.workers.yml
```

For a split web/control deployment, use the role-specific overlay so only the
singleton control process receives the listener and CA key:

```dotenv
COMPOSE_FILE=compose.yml:compose.roles.yml:compose.roles.workers.yml
```

Those two forms are pure remote mode. The split form must stay pure remote;
do not combine `compose.roles.workers.yml` with `compose.roles.docker.yml`,
`compose.roles.ad-vpn.yml`, or another local-runtime overlay. Although the
socket can be isolated from web replicas, local lifecycle routes still execute
on web and are not delegated to control. Giving web replicas the socket is not
an acceptable workaround.

To keep local Docker A&D/KotH while placing Jeopardy on workers in an
all-in-one deployment, set `RSCTF_WORKER_LOCAL_BACKEND=docker` and merge the
Docker socket overlay before the worker overlay. The worker overlay must be
last because it restores `RSCTF_CONTAINER_BACKEND=worker` after the Docker
overlay contributes the root-owned socket:

```dotenv
# all-in-one, local Docker without VPN
COMPOSE_FILE=compose.yml:compose.docker.yml:compose.workers.yml
```

An all-in-one hybrid can also retain local Docker A&D with WireGuard:

```dotenv
COMPOSE_FILE=compose.yml:compose.ad-vpn.yml:compose.workers.yml
```

The VPN companion grants `NET_RAW` to that singleton owner because its
iptables ipset matcher requires a raw socket; it does not enable packet capture.

If that hybrid also requires local packet capture, add the capture overlay
last. It enables capture and grants `NET_RAW` as one operation:

```dotenv
COMPOSE_FILE=compose.yml:compose.docker.yml:compose.workers.yml:compose.capture.yml
```

Do not combine any local-runtime or VPN overlay with the split worker overlay.
In addition to lifecycle delegation, the web tier must participate in durable
VPN policy request/acknowledgement but cannot initialize a worker-only backend
without a local runtime. Disabling VPN policy there would break fail-closed
coordination. Helm rejects split hybrid worker releases; the split Compose
overlay pins both services to `RSCTF_WORKER_LOCAL_BACKEND=none` and capture off.

Do not enable `RSCTF_TRAFFIC_CAPTURE_ENABLED` without the matching capture
overlay. Pure remote and non-capturing, non-VPN hybrid configurations keep both
capture and `NET_RAW` disabled. The Docker overlays explicitly run rsctf as root
because access to the daemon socket is already root-equivalent. Compose does
not provision Kubernetes ServiceAccounts or RBAC; use the all-in-one Helm
configuration below for a Kubernetes local backend.

Non-backend overlays, such as a host-specific live file, may follow only when
they do not change `RSCTF_CONTAINER_BACKEND`. Validate the merged result before
starting:

```bash
cd deploy
docker compose config --quiet
docker compose up -d
```

The overlay supplies the following variables inside the server container:

```dotenv
RSCTF_WORKER_LISTEN=0.0.0.0:9443
RSCTF_WORKER_PUBLIC_ENDPOINT=workers.ctf.example.com:9443
RSCTF_WORKER_SERVER_NAME=workers.ctf.example.com
RSCTF_WORKER_CA_CERT=/run/secrets/rsctf-worker/worker-ca.crt
RSCTF_WORKER_CA_KEY=/run/secrets/rsctf-worker/worker-ca.key
RSCTF_WORKER_SERVER_CERT=/run/secrets/rsctf-worker/worker-server.crt
RSCTF_WORKER_SERVER_KEY=/run/secrets/rsctf-worker/worker-server.key
RSCTF_WORKER_DEFAULT_OS=linux
RSCTF_WORKER_DEFAULT_ARCH=amd64
RSCTF_WORKER_LOCAL_BACKEND=none
```

`PUBLIC_ENDPOINT` is the address written into newly enrolled agents. It can be
different from `LISTEN` when a public TCP load balancer forwards another port.
Use raw TCP or TLS/SNI passthrough; do not terminate worker mTLS at Caddy,
Traefik, an HTTP Ingress, or a CDN.

The architecture setting is the placement default, not an emulation request.
For an ARM64-only fleet, set `RSCTF_WORKER_DEFAULT_ARCH=arm64` in Compose or
`workerBackend.defaultArchitecture=arm64` in Helm. In a mixed AMD64/ARM64 fleet,
set each workload's `workloadSpec.platform.architecture` explicitly so it lands
only on a compatible worker.

## Kubernetes server

Create the PKI Secret in the singleton release namespace:

```bash
kubectl -n rsctf create secret generic rsctf-worker-tls \
  --from-file=worker-ca.crt=worker-secrets/worker-ca.crt \
  --from-file=worker-ca.key=worker-secrets/worker-ca.key \
  --from-file=worker-server.crt=worker-secrets/worker-server.crt \
  --from-file=worker-server.key=worker-secrets/worker-server.key
```

On a fresh installation, enable the listener on an `all`, `control`, or
`network` release and pin the reviewed image digest:

```bash
helm upgrade --install rsctf charts/rsctf \
  --set-string image.digest="sha256:<verified-manifest-digest>" \
  --set-string secrets.jwtSecret="$RSCTF_JWT_SECRET" \
  --set-string secrets.identityHashKey="$RSCTF_IDENTITY_HASH_KEY" \
  --set containerBackend=worker \
  --set workerBackend.localBackend=none \
  --set trafficCapture.enabled=false \
  --set workerBackend.defaultOs=linux \
  --set workerBackend.defaultArchitecture=amd64 \
  --set workerPlane.enabled=true \
  --set workerPlane.existingSecret.name=rsctf-worker-tls \
  --set workerPlane.publicEndpoint=workers.ctf.example.com:9443 \
  --set workerPlane.serverName=workers.ctf.example.com \
  --wait
```

For an existing installation that is also changing the rsctf image, put these
settings in its values file and use the enforced
[maintenance cutover](./operations.md#update-helm). Do not use the direct Helm
command above to roll an incompatible image under old serving Pods. A
configuration-only change at the already-running digest does not migrate the
database.

The chart creates a separate `<release>-rsctf-workers` raw TCP Service, a
`LoadBalancer` on port 9443 by default. It never adds this socket to the HTTP
Ingress. With a split `engine`/`network` topology, enable `workerPlane` only on
the one `network` release; other roles can select `containerBackend=worker`
without mounting the CA key. A TCP ingress/controller must use TLS passthrough
to the worker Service.

With `workerBackend.localBackend=none`, Kubernetes hosts the RSCTF control
plane only. Worker workloads still run through Docker on enrolled Linux
machines.

To retain the existing Kubernetes-backed A&D/KotH data plane while Jeopardy
runs on enrolled workers, set:

```yaml
workerBackend:
  localBackend: kubernetes
kubernetes:
  adServiceCidr: 10.96.0.0/12
  networkPolicyEnforced: true
```

On an all-in-one `runtimeRole=all` release, the chart then mounts the Pod's
ServiceAccount token, creates the same
namespace-scoped Role and RoleBinding used by `containerBackend=kubernetes`,
and emits all `RSCTF_K8S_*` settings. The monolith may let Helm create its
isolated challenge namespace. The chart rejects a non-`none` worker local
backend on every split role until local lifecycle requests can be delegated
from web to a singleton owner. Hybrid VPN is likewise supported only by the
all-in-one `runtimeRole=all` release.

Docker-local hybrid mode is also available in Helm:

```yaml
workerBackend:
  localBackend: docker
docker:
  socket:
    enabled: true
```

That mode runs the rsctf container as root and mounts the host Docker socket.
It permits the existing local packet-capture option. VPN is also supported on
an all-in-one `runtimeRole=all` release; split worker+VPN is rejected as
described above. Treat the socket as root access to the Kubernetes node and use
a dedicated node.

## Prepare the Docker worker

Use a dedicated Linux host or VM; sharing a general-purpose host is unsupported
for production. Docker's `internal` bridge blocks routed
container egress to the LAN and Internet, but a container can still address the
bridge's host-side gateway. The agent therefore refuses to start without
`--accept-host-network-boundary`. That flag is an acknowledgement, not a
firewall: keep secrets and unrelated services off the worker and restrict
host-gateway traffic with the VM/host firewall. The agent never publishes
challenge ports and never modifies the host firewall.

Writable-layer quotas are detected automatically. To enforce them, use
`overlay2` with Docker's data root on XFS mounted with project quotas (`pquota`),
or another driver for which Docker supports the per-container `size` option.
Confirm `docker info` reports `Storage Driver: overlay2` and `Backing Filesystem:
xfs`. Without quota support, the worker warns and continues; the Workers page
reports the missing quota. Set `RSCTF_WORKER_ALLOW_UNBOUNDED_STORAGE=false` or
pass `--allow-unbounded-storage=false` to the native agent to require quotas.
The free-space watchdog remains active but is not a per-container disk limit.

The agent applies the smaller of that worker-wide ceiling and each service's
`resources.storageBytes` request. Legacy stored workload definitions receive a
512 MiB default when revalidated. Protocol revision 3 requires a coordinated
server and worker upgrade. Hosted A&D ZIP-patch services are stateless.
See the [pre-deployment inventory](operations.md#stateless-hosted-ad-cutover).

Give Docker an explicit, bounded address pool sized for the event. For example,
`/etc/docker/daemon.json` can reserve 256 isolated `/24` workload networks:

```json
{
  "default-address-pools": [
    { "base": "172.30.0.0/16", "size": 24 }
  ]
}
```

Restart Docker after changing its data root, mount, or address pools. The agent
caps advertised workload-network slots by the detected pool, advertises a
separate per-workload replica limit from the pool's endpoint capacity, and
rejects an operator slot override above the network limit. It also creates the
persistent `rsctf-worker-owner` Docker
volume as an atomic daemon-ownership sentinel; two worker identities cannot
share one daemon. To replace an identity, drain it, remove its managed workloads
and networks, then deliberately remove the sentinel before enrolling the new
identity.

## Install and enroll a worker

In **Admin → Workers**, **Awaiting enrollment** means no certificate has been
issued. **Enrolled · awaiting platform report** means enrollment succeeded and
the agent has not reported its operating system yet. Start the agent and check
its control connection. The separate Online/Offline status shows connectivity.

The simplest supported path is the command shown after creating a worker at
`/admin/workers`:

```sh
(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" https://ctf.example/install/worker && sh "$t" --server-url https://ctf.example)
```

For a native Windows-container host, open Administrator PowerShell:

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://ctf.example/install/worker.ps1))) -ServerUrl https://ctf.example
```

The Linux bootstrap uses POSIX `sh` and the flags shared by GNU and BusyBox
`wget`; it automatically uses `sudo` or `doas` when the current account is not
root. It automatically starts an installed but stopped Docker daemon using the
host's supported service manager and verifies daemon readiness. When systemd is
active, it installs the native binary under a dedicated account. Without
systemd, it imports that same verified static binary into a minimal local image,
stores identity in the labeled `rsctf-worker-state` volume, and starts
`rsctf-worker-agent` with Docker's `unless-stopped` supervision, bounded logs, a
read-only root filesystem, dropped capabilities, and `no-new-privileges`. The
Windows bootstrap uses built-in PowerShell HTTP
support. Before changing the host or asking for a token, each bootstrap requires
the RSCTF `/healthz` readiness check to return HTTP 200 with the exact body
`ok`. They verify the worker archive against the release SHA-256 checksum,
prompt privately for the separately displayed one-use token, enroll, and start
the service, supervised container, or scheduled task.
After startup, the agent creates its protected local readiness marker only after
RSCTF accepts the authenticated mTLS control session; it removes the marker when
that session ends. The bootstrap waits for that marker to remain stable before
reporting success. A process that merely starts, exits after a few seconds, or
keeps retrying an unreachable control endpoint is reported as offline with
service diagnostics instead of as a successful installation. A fresh enrollment
also requires typing `DEDICATED` to acknowledge the host boundary. Neither
accepts enrollment credentials in a URL, command argument, or environment
variable.
Running one without a valid 15-minute token cannot authorize a new worker. A
repeat run upgrades the binary and preserves an existing mTLS identity instead
of overwriting it or consuming another token. Before prompting for that token,
the installed agent runs `doctor`, which verifies Docker connectivity, the
daemon platform, and writable-layer quota support. Missing quota support warns
and continues in automatic mode. A failed preflight does
not consume the enrollment token.

Docker-supervised mode uses host networking because the agent must dial private
challenge-container bridge addresses. Docker Desktop 4.34 or newer must have
host networking enabled in Settings before enrollment. Docker Desktop's Linux
`overlayfs` storage normally does not provide per-container writable-layer quotas.
The default automatic mode warns and continues; no extra flag is needed:

```sh
(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" https://ctf.example/install/worker && sh "$t" --server-url https://ctf.example)
```

The free-space floor remains active, but without a per-container quota one
challenge can consume the daemon's shared storage. Monitor available disk space
and use quota-capable storage when per-challenge disk isolation is needed.

## Verify enrollment on LAN and NetBird

Use an isolated deployment and a disposable worker host with no scheduled
workloads. Run once on the LAN and once through NetBird. Use a fresh worker
identity and test participant for each run. Record the release digest, agent
version, path name and times. Keep enrollment tokens, profile contents,
certificate identifiers and addresses out of the record.

1. Record the initial counts of workers and test peers and the expected
   route and access rules. Use the configured HTTPS origin and the worker
   control endpoint with their normal certificate checks. Confirm the actual
   path for **both** connections. A successful browser visit establishes
   only the path to the website.
2. Follow [manual enrollment](#manual-linux-enrollment) on a prepared Linux
   host. After creating the worker, reload **Admin → Workers**. Expect
   **Awaiting enrollment** and **Offline**. Complete `enroll` and pause before
   starting the agent. The one-line installer starts the agent immediately
   and can skip this observation.
3. Reload the same worker. Expect **Enrolled · awaiting platform report**
   and **Offline**. Start the agent. Confirm **Online**, the correct OS,
   architecture and runtime, and a first session on the same worker.
   Stop the agent and wait for disconnect or lease expiry. Confirm
   **Offline** with the platform still visible.
4. Separately use the test participant's [personal WireGuard profile](../players/attack-defense.md#32-connect-to-the-vpn).
   Confirm a new handshake and a successful connection to the team's own
   disposable service over the selected path. Record the handshake time
   and outcome. A NetBird connection alone cannot establish that the
   event tunnel worked.
5. Disconnect and remove the test profile, retire the disposable event
   and verify the test peer disappears from the managed VPN. Follow
   [worker removal](#uninstall-a-worker) for the idle test worker.
   Remove any temporary diagnostics and compare the worker, peer, route
   and access-rule inventories with the starting state. Report any
   difference before moving to the next path.

## Uninstall a worker

First drain the worker, wait for its managed workloads to be removed, and set it
to `Disabled` in `/admin/workers`. Then run the matching one-line command.

Linux:

```sh
(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" https://ctf.example/install/worker && sh "$t" --uninstall)
```

Windows, from Administrator PowerShell:

```powershell
& ([scriptblock]::Create((Invoke-RestMethod https://ctf.example/install/worker.ps1))) -Uninstall
```

Both commands refuse to proceed while RSCTF-managed containers or networks
remain and require typing `REMOVE`. They stop and unregister the service/task,
or the labeled Docker-supervised agent, remove its executable or local image,
delete the local mTLS identity directory or named volume, and remove the
worker's Docker ownership marker. Name collisions without the expected RSCTF
labels are never deleted.

A retired worker can be removed from `/admin/workers`: set it to `Disabled`,
select **Delete**, and type its exact name. The server transaction rejects
deletion unless the identity is offline and has no workload rows. A successful
deletion revokes its registered certificate and invalidates any outstanding
one-use enrollment token. Workers with workload history remain `Disabled` audit
records and cannot be deleted. Do not delete worker rows directly from
PostgreSQL.

## Verify installer provenance

Beginning with tagged releases, the
[worker installer](https://github.com/dimasma0305/rsctf/blob/main/scripts/install-worker.sh)
detects Linux AMD64 or ARM64 and downloads the latest tagged archive from
[GitHub Releases](https://github.com/dimasma0305/rsctf/releases), verifies its
SHA-256 checksum and GitHub build attestation, then installs the selected
service mode. Systemd mode creates the dedicated `rsctf-worker` account, state
directory, and unit. Docker mode imports a minimal labeled image; the bootstrap
then creates its labeled state volume and supervised container. Install a
current system-wide GitHub CLI with
`gh attestation verify` support first. Download the installer release asset and
verify its provenance before running it as root. The local attestation bundle
means the worker does not need a GitHub login or token:

```bash
(
  set -euo pipefail
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  curl_args=(--disable --fail --silent --show-error --location \
    --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 15 \
    --max-time 300 --retry 5 --retry-all-errors --retry-max-time 300 \
    --speed-limit 1024 --speed-time 30)
  version="$(curl "${curl_args[@]}" --max-filesize 1048576 \
    -o /dev/null -w '%{url_effective}' \
    https://github.com/dimasma0305/rsctf/releases/latest)"
  version="${version##*/}"
  [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
  base="https://github.com/dimasma0305/rsctf/releases/download/${version}"
  curl "${curl_args[@]}" --max-filesize 1048576 \
    -o "$tmp/install-worker.sh" "$base/install-worker.sh"
  curl "${curl_args[@]}" --max-filesize 16777216 \
    -o "$tmp/attestation.json" \
    "$base/rsctf-worker-agent-attestation.json"
  gh attestation verify "$tmp/install-worker.sh" \
    --bundle "$tmp/attestation.json" \
    --hostname github.com \
    --repo dimasma0305/rsctf \
    --signer-workflow dimasma0305/rsctf/.github/workflows/worker-agent-release.yml \
    --source-ref "refs/tags/$version" \
    --deny-self-hosted-runners
  sudo sh "$tmp/install-worker.sh" --version "$version"
)
```

On upgrade, an already-active systemd worker is restarted after the verified
binary and unit are replaced. That install phase is transactional: if reload,
enable, or restart fails, the installer restores the previous binary, unit,
documentation files, and enabled state, then restarts the restored release when
needed. Docker-supervised upgrades retain the old container until the new image
holds a stable, server-accepted mTLS session; a failed health gate restores the
old container and its previous running state. Both modes exit with an error if
recovery is incomplete. The idempotent nologin service identity,
Docker-group membership, and state directory are retained for a safe systemd
retry; the labeled Docker state volume is retained across container upgrades.
A fresh installation remains stopped until enrollment succeeds.

To pin a production installation, select the release explicitly, verify its
installer, inspect it, and pass the same tag to the installer:

```bash
VERSION=vX.Y.Z
(
  set -euo pipefail
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  curl_args=(--disable --fail --silent --show-error --location \
    --proto '=https' --proto-redir '=https' --tlsv1.2 --connect-timeout 15 \
    --max-time 300 --retry 5 --retry-all-errors --retry-max-time 300 \
    --speed-limit 1024 --speed-time 30)
  base="https://github.com/dimasma0305/rsctf/releases/download/${VERSION}"
  curl "${curl_args[@]}" --max-filesize 1048576 \
    -o "$tmp/install-worker.sh" "$base/install-worker.sh"
  curl "${curl_args[@]}" --max-filesize 16777216 \
    -o "$tmp/attestation.json" \
    "$base/rsctf-worker-agent-attestation.json"
  gh attestation verify "$tmp/install-worker.sh" \
    --bundle "$tmp/attestation.json" \
    --hostname github.com \
    --repo dimasma0305/rsctf \
    --signer-workflow dimasma0305/rsctf/.github/workflows/worker-agent-release.yml \
    --source-ref "refs/tags/$VERSION" \
    --deny-self-hosted-runners
  less "$tmp/install-worker.sh"
  sudo sh "$tmp/install-worker.sh" --version "$VERSION"
)
```

An untagged checkout does not have corresponding downloadable assets. Releases
contain `install-worker.sh`, `install-worker.ps1`, the two Linux archives, the
Windows AMD64 archive, the Docker deployment `install.sh` and
`rsctf-deployment-bundle.tar.gz`, their shared `SHA256SUMS`, and
`rsctf-worker-agent-attestation.json`. The exact asset set is checked before
publication. The explicit
`--skip-attestation` installer option falls back to co-hosted HTTPS and checksum
verification; reserve that weaker mode for controlled recovery or development.

## Manual Linux enrollment

On a trusted admin workstation, create a worker through the RSCTF admin API.
The returned enrollment token is nested at `.enrollment.token`, is shown once,
and expires after 15 minutes. Responses containing a one-time worker token or a
newly issued certificate carry `Cache-Control: private, no-store`; continue to
treat the response as a secret even though compliant browsers and proxies will
not retain it:

```bash
set -o pipefail
read -rsp 'RSCTF admin token: ' RSCTF_ADMIN_TOKEN
printf '\n'
printf 'Authorization: Bearer %s\n' "$RSCTF_ADMIN_TOKEN" |
  curl --fail-with-body \
    --request POST \
    --header @- \
    --header 'Content-Type: application/json' \
    --data '{"name":"linux-event-host"}' \
    https://ctf.example/api/admin/workers |
  jq -er '.enrollment.token'
unset RSCTF_ADMIN_TOKEN
```

Copy only that one-time token to the worker through a secure operator channel;
never copy or configure `RSCTF_ADMIN_TOKEN` on the worker. On the worker, cache
sudo authorization before connecting the secret to the agent's standard input.
The non-interactive `sudo -n` prevents a sudo password prompt from consuming
the enrollment token:

```bash
sudo -v
read -rsp 'One-time enrollment token: ' ONE_TIME_TOKEN
printf '\n'
printf '%s\n' "$ONE_TIME_TOKEN" |
  sudo -n -u rsctf-worker -- /usr/local/bin/rsctf-worker-agent enroll \
    --server-url https://ctf.example \
    --token-stdin \
    --state-dir /var/lib/rsctf-worker
unset ONE_TIME_TOKEN

sudo systemctl enable --now rsctf-worker-agent
sudo systemctl status --no-pager rsctf-worker-agent
```

The agent creates its private key and CSR locally; the key is never uploaded.
Run enrollment as `rsctf-worker`, as above. If provisioning must enroll as
root, also pass `--unix-service-uid "$(id -u rsctf-worker)"` so the state
directory and every identity file are transferred to the service account. Do
not leave a root-owned identity for a service that runs as `rsctf-worker`.
`--token-stdin` keeps the secret out of the local process list. A protected
temporary `--token-file` is also supported; delete it immediately afterward.

The server consumes a token when it signs the certificate. If the response is
lost or local identity-file persistence fails afterward, issue a new token from
the admin API and repeat enrollment; the new certificate supersedes the old
one and disconnects any old session.

For suspected key compromise, rotate without briefly reviving the old
credential: set the worker to `Disabled`, stop its service, issue a replacement
token, and enroll the same worker into a fresh state directory owned by
`rsctf-worker` (or use `--unix-service-uid` during root provisioning). The
replacement certificate is accepted for enrollment while the node remains
disabled, but neither old nor new certificate can open a worker session in that
state. Point the service at the new `worker.json`, explicitly set the worker to
`Enabled`, and then start it. Enrollment intentionally uses create-new files;
do not overwrite the old identity directory in place. Remove it only after the
new session and inventory are healthy.

The enrollment request uses the normal HTTPS API. After enrollment, control
and proxied data use the separate address returned by the server, such as
`workers.ctf.example.com:9443`. Allow outbound TCP from the worker to both
addresses.

### Automatic certificate renewal

Updated servers advertise `certificateRenewal` in the control-session welcome.
Updated agents check at connection and hourly, requesting renewal when at most
29 days remain on their 90-day certificate. Servers accept renewal within 30
days of expiry. Older servers omit the capability; older agents continue using
their existing enrollment identity and require planned renewal by enrollment.
Upgrade both components before relying on automatic renewal.

Renewal uses the authenticated mTLS session and a locally signed CSR. The agent
keeps its existing private key. This renews the certificate; use the disabled
worker enrollment procedure above to replace a compromised key or change CA.
The server stores one recovery response per worker, bound to the operation ID,
CSR digest, and current certificate. An identical retry returns the identical
certificate. Another worker, changed CSR, revoked identity, or stale session
cannot recover that operation. Rotation ends the previous durable session;
the next connection obtains a newer session epoch.

For a lost reply, the old certificate can reconnect for up to seven days,
capped by its original expiry. The mapping stops working immediately after a
manual enrollment changes the current identity. Heartbeat lease extensions
revalidate the connection's exact certificate, so an existing TLS connection
cannot keep renewing its session after the overlap ends. The coalesced durable
heartbeat interval bounds detection for an already-connected worker.

The agent atomically publishes its protected pending operation before sending
it, validates the returned worker identity, public key and validity period,
then fsyncs and atomically replaces the certificate. It reconnects with the new
certificate and retries an interrupted operation after restart. The private
key is never rewritten. POSIX systems also fsync parent directories; Windows
uses the existing platform durability helper. Keep clocks synchronized: the
issuer allows five minutes before issuance, and a certificate that is not yet
valid locally is retained as a pending retry without replacing the old file.
An agent left offline beyond certificate expiry still needs enrollment recovery.

Monitor the active-worker certificate expiry gauges in
[monitoring](monitoring.md). Alert on a nonzero seven-day count and on an
expired count, and check sample freshness. A healthy renewing fleet should not
reach the seven-day alert threshold.

`--accept-host-network-boundary` is mandatory for every production run. Keep
the default 512 MiB writable-layer limit and 5 GiB free-space floor unless the
event's capacity model calls for stricter values.

For long-running systemd use, keep the service under its dedicated account and
protect `/var/lib/rsctf-worker`: it contains the worker's mTLS private key.
`/run/rsctf-worker-agent/connected` exists only while the server has accepted
the current control session; do not create it manually. Follow logs with
`sudo journalctl -u rsctf-worker-agent --follow`. In Docker-supervised mode,
protect the `rsctf-worker-state` volume and inspect the agent with:

```sh
docker ps --filter name=rsctf-worker-agent
docker logs --follow rsctf-worker-agent
```

Do not manually replace the agent container or attach the identity volume to
another container. Rerun the same verified one-line bootstrap for upgrades.

### Verify or build manually

The installer performs checksum verification automatically. For a manual
download, select the asset matching `uname -m` (`amd64` for `x86_64`, `arm64`
for `aarch64`), download it and `SHA256SUMS` from the same tag, then verify:

```bash
VERSION=vX.Y.Z
ARCH=amd64
ASSET="rsctf-worker-agent-linux-${ARCH}.tar.gz"
BUNDLE=rsctf-worker-agent-attestation.json
BASE="https://github.com/dimasma0305/rsctf/releases/download/${VERSION}"

curl --disable -fLO "${BASE}/${ASSET}"
curl --disable -fLO "${BASE}/SHA256SUMS"
curl --disable -fLO "${BASE}/${BUNDLE}"
awk -v asset="$ASSET" '$2 == asset { print }' SHA256SUMS | sha256sum --check -

# Independent provenance verification with GitHub CLI:
gh attestation verify "$ASSET" \
  --bundle "$BUNDLE" \
  --hostname github.com \
  --repo dimasma0305/rsctf \
  --signer-workflow dimasma0305/rsctf/.github/workflows/worker-agent-release.yml \
  --source-ref "refs/tags/$VERSION" \
  --deny-self-hosted-runners
```

To build instead, install Rust and a musl toolchain, clone the repository, and
choose the target matching the Linux host:

```bash
# AMD64: x86_64-unknown-linux-musl
# ARM64: aarch64-unknown-linux-musl
TARGET=x86_64-unknown-linux-musl
rustup target add "$TARGET"
cargo build --manifest-path agents/worker-agent/Cargo.toml \
  --release --target "$TARGET" --locked
sudo install -m 0755 \
  "agents/worker-agent/target/${TARGET}/release/rsctf-worker-agent" \
  /usr/local/bin/rsctf-worker-agent
```

The source build changes only how the binary is obtained. Use the same
dedicated account, state ownership, enrollment, and systemd configuration as a
native release installation, or reproduce the Docker-supervised image and
volume constraints documented above.

### Native Windows worker

Open Administrator PowerShell on a dedicated Windows container host and run the
command shown by `/admin/workers`. The installer verifies the Windows archive's
SHA-256 checksum, protects program and identity directories with SYSTEM/admin-only
ACLs, enrolls through a hidden token prompt, and installs an auto-restarting
SYSTEM scheduled task. Docker must report `OSType=windows`; Linux-container mode
is rejected. The Windows host needs outbound access to HTTPS and the worker TCP
endpoint, with no inbound forwarding.

Windows worker archives use a 32 GiB writable-layer ceiling by default because
Windows base images are substantially larger than Linux images. The runtime
still enforces a free-space floor, bounded logs, memory/CPU limits, Hyper-V
isolation, and HCN endpoint ACL verification before container start. A failed
or unidentifiable ACL keeps a new container stopped and removes an unsafe
adopted container so the server can recreate it. To schedule ordinary registry
images to Windows workers, set
`RSCTF_WORKER_DEFAULT_OS=windows` on the RSCTF control process; a worker-local
image automatically targets its owning worker's reported platform.

## Capacity and placement labels

The agent detects Docker host capacity. Operators can reserve headroom or
define placement constraints with run flags or environment variables:

```bash
sudo -u rsctf-worker /usr/local/bin/rsctf-worker-agent run \
  --config /var/lib/rsctf-worker/worker.json \
  --accept-host-network-boundary \
  --cpu-millis 12000 \
  --memory-bytes 25769803776 \
  --slots 120 \
  --label region=event-a \
  --label trust=dedicated
```

The corresponding variables are `RSCTF_WORKER_CPU_MILLIS`,
`RSCTF_WORKER_MEMORY_BYTES`, `RSCTF_WORKER_SLOTS`, and the comma-separated
`RSCTF_WORKER_LABELS`. `RSCTF_WORKER_DOCKER_ENDPOINT` overrides `local` with a
Unix socket path.

Without an override the agent advertises the detected host minus a reserve for
Docker, the agent, networking, and maintenance: the larger of one tenth and
1 CPU for CPU, and the larger of one tenth and 1 GiB for memory, never below
1 CPU and 512 MiB so a small development worker stays usable. An explicit
override replaces that default and may use the whole detected host, but it
cannot exceed the detected CPU, memory, or slot capacity. Do not point the
agent at an unauthenticated TCP Docker API. `--slots` counts isolated workload
networks, not containers or replicas.

The agent also bounds its own short-lived Docker Engine API calls. Reads
(`inspect`, `list`, `ping`, bounded file downloads) and lifecycle calls
(`create`, `start`, `stop`, `remove`, uploads, network changes, pulls) use
separate concurrency slots, queue waits, and per-call deadlines, and a call that
exceeds its deadline drops its daemon response stream. A rejected or timed-out
call fails the current command with a retryable `runtimeUnavailable` or
`timeout` error so the server's next reconciliation retries it; the wire
protocol is unchanged. Saturation is logged at most once per class every 30
seconds. The defaults are wider than the server's because Windows images and
Hyper-V starts are slower. Override them with these run flags or variables:

| Variable | Default | Purpose |
| --- | --- | --- |
| `RSCTF_WORKER_DOCKER_READ_CONCURRENCY` | `16` | Concurrent short-lived Docker reads (`1..256`) |
| `RSCTF_WORKER_DOCKER_READ_DEADLINE_SECS` | `10` | Deadline for one Docker read (`1..3600`) |
| `RSCTF_WORKER_DOCKER_READ_QUEUE_WAIT_SECS` | `5` | Longest a read waits for a slot before it is rejected (`1..3600`) |
| `RSCTF_WORKER_DOCKER_LIFECYCLE_CONCURRENCY` | `4` | Concurrent lifecycle calls including pulls (`1..256`) |
| `RSCTF_WORKER_DOCKER_LIFECYCLE_DEADLINE_SECS` | `60` | Deadline for one lifecycle call other than a pull (`1..3600`) |
| `RSCTF_WORKER_DOCKER_LIFECYCLE_QUEUE_WAIT_SECS` | `30` | Longest a lifecycle call waits for a slot before it is rejected (`1..3600`) |
| `RSCTF_WORKER_DOCKER_PULL_DEADLINE_SECS` | `600` | Deadline for one image pull (`1..3600`) |

An out-of-range value is rejected at startup.

## Images

Portable workloads use an immutable repository digest:

```text
registry.example/ctf/service@sha256:…
```

A locally built image can be pinned to one exact worker without a hosted
registry:

```text
worker://018f3c6a-d79b-7cc0-8f68-8fdbad0f57bb/sha256:…
```

The worker-local form cannot fail over to another machine. Use a portable OCI
repository digest when multiple workers must be eligible for a workload.

## Configure a multi-service challenge

The organizer API accepts `workloadSpec` on the existing challenge update
endpoint. The example below runs three stateless application replicas beside
one Redis service; the primary endpoint is the application HTTP port.

```json
{
  "workloadSpec": {
    "gameKind": "jeopardy",
    "platform": {
      "operatingSystem": "linux",
      "architecture": "amd64"
    },
    "services": [
      {
        "name": "app",
        "image": {
          "type": "registryDigest",
          "repository": "registry.example/ctf/app",
          "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        },
        "resources": { "cpuMillis": 500, "memoryBytes": 268435456 },
        "replicas": 3,
        "stateless": true,
        "environment": { "CACHE_HOST": "cache" },
        "ports": [
          { "name": "http", "containerPort": 8080, "protocol": "tcp" }
        ]
      },
      {
        "name": "cache",
        "image": {
          "type": "registryDigest",
          "repository": "registry.example/library/redis",
          "digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        },
        "resources": { "cpuMillis": 250, "memoryBytes": 134217728 },
        "replicas": 1,
        "stateless": false,
        "environment": {},
        "ports": [
          { "name": "redis", "containerPort": 6379, "protocol": "tcp" }
        ]
      }
    ],
    "primaryEndpoint": { "service": "app", "port": "http" },
    "flagTarget": { "service": "app", "path": "/flag" }
  }
}
```

Send that object with `PUT /api/edit/games/{gameId}/challenges/{challengeId}`.
Omit `workloadSpec` to preserve the current setting; send
`{"workloadSpec":null}` to return to the legacy single-container definition.
Only StaticContainer and DynamicContainer challenges accept this field.

Saving changes defines future launches but does not silently replace running
instances. Use **Save and roll out** in the editor, or call
`POST /api/edit/games/{gameId}/challenges/{challengeId}/workload/rollout`, to
apply the saved service/replica shape to active trusted-worker instances. The
response reports matched, updated, stale, incompatible, capacity-rejected, and
failed counts. The editor fences the action to the definition returned by its
save; a concurrent edit returns `409` instead of rolling out another editor's
definition. The endpoint immediately publishes the new generation, workload
identity, and primary port as a fence in container bookkeeping, then waits up
to 90 seconds for that exact generation to report Ready. The proxy keeps the
instance unreachable until that Ready observation; a generation that finishes
after the request timeout becomes routable without leaving stale bookkeeping.
Only a generation observed Ready during the wait is counted as updated.
Each successful workload preserves the per-instance team ID and flag, creates
missing replicas, and removes surplus replicas. This generation is a lifecycle
fence only; it is not A&D/KotH score versioning.

Live rollout replaces the workload generation, so it is accepted only when
every service explicitly sets `stateless: true`. A definition containing a
stateful service, such as the Redis service in the example above, can still be
saved for new launches but must be drained and recreated deliberately; RSCTF
will not silently discard its local state during scale-up or scale-down.

The worker registers the flag path and replica count when it reconciles a
workload. For file deliveries it saves the latest sequence and a digest in its
state directory. After a restart it can retry that sequence and verify the file
on every replica. An existing workload first reconciled by an older agent needs
one reconciliation on the upgraded agent before its first file delivery.
On Linux the delivered file has mode `0600`. Set the image's Dockerfile
`USER` to the account that reads it. Docker assigns the file to that user.

For a confirmed file delivery, the server requires the connected agent to
advertise `verifiedFlagDelivery`. It waits for the final result for that request
on the same session. An accepted command can still fail if a replica disappears
or the file cannot be read back. A timeout or reconnect leaves delivery
unconfirmed.

For hosted A&D, the worker exposes the registered `flagTarget.path` as
`RSCTF_FLAG_FILE`. The server delivers each flag separately after launch.
Keep `RSCTF_FLAG` out of the service image and workload definition.

For Jeopardy runtime flags, `flagTarget.service` is mandatory and
must select exactly one service. RSCTF injects the value as `RSCTF_FLAG` only into
that service. The Jeopardy adapter does not write a file. RSCTF
rejects the launch instead of guessing a service when the target is absent. Do
not place secrets in the base `environment` map because the complete desired
workload is persisted for reconciliation.

## Scaling, maintenance, and failure behavior

RSCTF reserves aggregate CPU and memory for every replica plus one isolated
network slot per workload. Placement also requires the worker's advertised
per-network replica limit to cover the complete workload. All services and
replicas belonging to one workload stay on the selected Docker worker. Replicas
improve per-instance throughput but do not provide worker-level high
availability. Add or remove worker hosts to change placement capacity; use
portable repository digests so new workloads can select any compatible worker,
and use workload replicas only for stateless Jeopardy services.

Set a worker to `Draining` before planned shutdown. Draining prevents new
placements but preserves current routes. An offline worker keeps its durable
assignments; RSCTF does not silently move stateful A&D or KotH workloads.

On reconnect, the agent inventories labelled Docker objects and adopts only
the matching worker, assignment, generation, and specification hash. Old
sessions and delayed commands cannot publish a route or delete a replacement.

- A missed worker lease removes routes; it does not score a service as down.
- Workloads continue running during a temporary control-plane disconnect.
- Reconnect adopts matching labelled resources instead of creating duplicates.
- Destroy releases capacity only after the current assignment reports `Absent`.
- Disabling a worker fences its current certificate session immediately.

## Current limitations

- The agent runtime is Docker only. It does not manage Kubernetes Pods.
- Windows workers are AMD64-only and require native Windows-container mode,
  `windowsfilter`, Hyper-V isolation, and HCN v2 endpoint ACL support. The
  runtime fails closed when it cannot apply and read back its deny-egress ACL.
- Hosted A&D supports one service and one replica on a trusted Linux worker.
  Enable the A&D VPN on its network owner and give that owner a usable address
  in the services subnet. Keep challenge egress and host packet capture off.
  In hybrid mode, select the worker using the organizer's
  `worker://<worker-id>/sha256:<image-id>` starter and the default runtime
  profile. A player can then use the Toolkit's SSH key or activate a staged
  ZIP revision. Both rollback choices keep the same assignment and registered
  data directory. The worker must be able to pull the staged image by digest.
  KoTH continues to use the local backend in all-in-one hybrid deployments.
- Registry authentication and image builds are not implemented in the agent.
  Use a registry it can pull without credentials or preload an immutable image
  and use a worker-local reference. Server-side archive builds remain usable
  for local Docker A&D/KotH in all-in-one hybrid mode, but a Jeopardy challenge
  routed to workers must use one of those portable or explicitly worker-scoped
  image forms.
- A workload reports `Ready` only after every declared TCP port on every running
  replica accepts a connection. Successful container probes are cached to keep
  reconciliation cheap; a failed proxy dial invalidates that container's cached
  result so the next inventory pass probes it again. This is bounded TCP
  reachability for startup and recovery, not continuous or configurable
  application-level health monitoring.
- The A&D bastion opens an interactive shell on the team's published Linux
  assignment using the container image's configured user. Updated agents
  advertise this as `interactiveExec`. Use ZIP revisions for a recorded source
  diff on remote workers. The hosted SSH file observer runs on local backends.
  Updated agents renew certificates automatically. Key replacement uses
  deliberate enrollment.
- Every workload receives a dedicated Docker network. Linux marks it
  `internal`; Windows combines a private NAT network with a verified HCN
  deny-egress ACL and a resolver without external DNS forwarding. The agent
  reaches named service ports directly on that network, and no host port is
  published. Docker still makes the network's host-side gateway addressable
  from a container. The mandatory acknowledgement and dedicated firewalled
  host/VM are therefore part of the security boundary. Registry images are
  pulled through the host Docker daemon before containers start.
