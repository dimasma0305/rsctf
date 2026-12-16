#!/usr/bin/env bash

set -euo pipefail

REPOSITORY_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly REPOSITORY_ROOT
TEMP_DIRECTORY="$(mktemp -d)"
readonly TEMP_DIRECTORY
trap 'rm -rf -- "$TEMP_DIRECTORY"' EXIT

readonly PINNED_IMAGE="ghcr.io/dimasma0305/rsctf@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
readonly FIXTURE_BASE="https://fixture.example/releases/download/v1.2.3"
readonly SHIM="$REPOSITORY_ROOT/scripts/test-install-shim.sh"
readonly BOOTSTRAP="$TEMP_DIRECTORY/bootstrap/install.sh"
readonly TEST_BIN="$TEMP_DIRECTORY/bin"

mkdir -p "${BOOTSTRAP%/*}" "$TEST_BIN"
install -m 0755 "$REPOSITORY_ROOT/scripts/install.sh" "$BOOTSTRAP"
for command in curl docker gh; do
  ln -s "$SHIM" "$TEST_BIN/$command"
done

make_fixture() {
  local fixture=$1 package="$TEMP_DIRECTORY/package"
  rm -rf -- "$package"
  mkdir -p \
    "$fixture" \
    "$package/rsctf/deploy/event-vpn" \
    "$package/rsctf/deploy/postgres/init" \
    "$package/rsctf/scripts"
  install -m 0644 "$REPOSITORY_ROOT"/deploy/compose*.yml "$package/rsctf/deploy/"
  install -m 0644 \
    "$REPOSITORY_ROOT/deploy/Caddyfile" \
    "$REPOSITORY_ROOT/deploy/koth-reporter.Caddyfile" \
    "$REPOSITORY_ROOT/deploy/README.md" \
    "$REPOSITORY_ROOT/deploy/.env.example" \
    "$REPOSITORY_ROOT/deploy/.gitignore" \
    "$package/rsctf/deploy/"
  install -m 0644 \
    "$REPOSITORY_ROOT/deploy/event-vpn/Corefile" \
    "$package/rsctf/deploy/event-vpn/"
  install -m 0644 \
    "$REPOSITORY_ROOT/deploy/postgres/init/00-pg-stat-statements.sql" \
    "$package/rsctf/deploy/postgres/init/"
  install -m 0755 \
    "$REPOSITORY_ROOT/scripts/install.sh" \
    "$REPOSITORY_ROOT/scripts/manage.py" \
    "$REPOSITORY_ROOT/scripts/rsctf_services.py" \
    "$REPOSITORY_ROOT/scripts/compose-maintenance-cutover.sh" \
    "$REPOSITORY_ROOT/scripts/kubernetes-maintenance-cutover.sh" \
    "$REPOSITORY_ROOT/scripts/docker-proxy-firewall.sh" \
    "$package/rsctf/scripts/"
  printf 'RSCTF_RELEASE_VERSION=v1.2.3\nRSCTF_RELEASE_IMAGE=%s\n' "$PINNED_IMAGE" \
    > "$package/rsctf/deploy/release.env"
  install -m 0755 "$REPOSITORY_ROOT/rsctf" "$package/rsctf/rsctf"
  tar -C "$package" -czf "$fixture/rsctf-deployment-bundle.tar.gz" rsctf
  (
    cd "$fixture"
    sha256sum rsctf-deployment-bundle.tar.gz > SHA256SUMS
    printf '{}\n' > rsctf-worker-agent-attestation.json
  )
}

run_installer() {
  local fixture=$1 target=$2 output=$3
  local invocation=("$BOOTSTRAP")
  shift 3
  if [[ ${RSCTF_TEST_PIPELINE:-0} -eq 1 ]]; then invocation=(-s --); fi
  : > "$TEMP_DIRECTORY/curl.log"
  : > "$TEMP_DIRECTORY/gh.log"
  env \
    "${RSCTF_TEST_ENV_ARGS[@]}" \
    PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    RSCTF_INSTALLER_FIXTURE="$fixture" \
    RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/curl.log" \
    RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
    bash "${invocation[@]}" \
      --install-dir "$target" \
      --mode local \
      --without-docker \
      --non-interactive \
      "$@" \
      < "$BOOTSTRAP" > "$output" 2>&1
}

readonly VALID_FIXTURE="$TEMP_DIRECTORY/valid-fixture"
make_fixture "$VALID_FIXTURE"

local_checkout="$TEMP_DIRECTORY/local-checkout"
mkdir -p "$local_checkout/scripts"
cp -a "$REPOSITORY_ROOT/deploy" "$local_checkout/deploy"
install -m 0755 "$REPOSITORY_ROOT/scripts/install.sh" "$local_checkout/scripts/install.sh"
install -m 0755 \
  "$REPOSITORY_ROOT/scripts/compose-maintenance-cutover.sh" \
  "$REPOSITORY_ROOT/scripts/kubernetes-maintenance-cutover.sh" \
  "$REPOSITORY_ROOT/scripts/docker-proxy-firewall.sh" \
  "$local_checkout/scripts/"
: > "$TEMP_DIRECTORY/local-curl.log"
env \
  PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  RSCTF_INSTALLER_FIXTURE="$VALID_FIXTURE" \
  RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/local-curl.log" \
  RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
  bash "$local_checkout/scripts/install.sh" \
    --image "$PINNED_IMAGE" \
    --mode local \
    --without-docker \
    --non-interactive \
    --configure-only \
    > "$TEMP_DIRECTORY/local.out" 2>&1
grep -qx "RSCTF_IMAGE=${PINNED_IMAGE}" "$local_checkout/deploy/.env"
test ! -s "$TEMP_DIRECTORY/local-curl.log"
grep -Fxq 'RSCTF_BOOTSTRAP_TOKEN=' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_BOOTSTRAP_AUTO=true' "$local_checkout/deploy/.env"
! grep -Fq 'Setup token:' "$TEMP_DIRECTORY/local.out"
local_identity_key="$(sed -n 's/^RSCTF_IDENTITY_HASH_KEY=//p' "$local_checkout/deploy/.env")"
local_jwt="$(sed -n 's/^RSCTF_JWT_SECRET=//p' "$local_checkout/deploy/.env")"
test "${#local_identity_key}" -eq 64
test "$local_identity_key" != "$local_jwt"
! grep -Fq -- "$local_identity_key" "$TEMP_DIRECTORY/local.out"
grep -Fxq 'RSCTF_CHALLENGE_PROXY_SUBNET=172.31.253.0/24' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_DOCKER_PROXY_BIND=172.31.253.1' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_CHALLENGE_PROXY_BRIDGE=rsctf-proxy0' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_USE_CAPTCHA=false' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_ALLOW_COMPETITION_HISTORY_PURGE=false' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_DB_MAX_CONNECTIONS=50' "$local_checkout/deploy/.env"
grep -Fq 'Copy the setup token shown in the first-start Docker logs.' \
  "$TEMP_DIRECTORY/local.out"

vpn_checkout="$TEMP_DIRECTORY/vpn-checkout"
mkdir -p "$vpn_checkout/scripts"
cp -a "$REPOSITORY_ROOT/deploy" "$vpn_checkout/deploy"
install -m 0755 "$REPOSITORY_ROOT/scripts/install.sh" "$vpn_checkout/scripts/install.sh"
env \
  PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  RSCTF_INSTALLER_FIXTURE="$VALID_FIXTURE" \
  RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/local-curl.log" \
  RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
  bash "$vpn_checkout/scripts/install.sh" \
    --image "$PINNED_IMAGE" \
    --mode caddy \
    --domain ctf.example.test \
    --with-ad-vpn \
    --public-entry ctf.example.test \
    --non-interactive \
    --configure-only \
    >"$TEMP_DIRECTORY/vpn.out" 2>&1
grep -Fxq \
  'COMPOSE_FILE=compose.yml:compose.caddy.yml:compose.ad-vpn.yml:compose.event-vpn-ingress.yml' \
  "$vpn_checkout/deploy/.env"
grep -Fxq 'RSCTF_EVENT_VPN_HUB_ADDRESS=10.13.0.1' "$vpn_checkout/deploy/.env"
grep -Fxq 'RSCTF_EVENT_VPN_BACKEND_IP=10.13.40.2' "$vpn_checkout/deploy/.env"
grep -Fxq 'RSCTF_EVENT_VPN_INGRESS_IP=10.13.40.253' "$vpn_checkout/deploy/.env"
test -f "$vpn_checkout/deploy/event-vpn/Corefile"
vpn_credential_key="$(sed -n 's/^RSCTF_EVENT_VPN_CREDENTIAL_KEY=//p' "$vpn_checkout/deploy/.env")"
test "${#vpn_credential_key}" -eq 64
test "$vpn_credential_key" != "$(sed -n 's/^RSCTF_JWT_SECRET=//p' "$vpn_checkout/deploy/.env")"
! grep -Fq -- "$vpn_credential_key" "$TEMP_DIRECTORY/vpn.out"

# Simulate a legacy install without personal VPN credentials. Upgrades must
# generate a missing key once, then preserve it on every subsequent invocation.
sed -i '/^RSCTF_EVENT_VPN_CREDENTIAL_KEY=/d' "$local_checkout/deploy/.env"

sed -i \
  -e 's/^RSCTF_DB_MAX_CONNECTIONS=50$/RSCTF_DB_MAX_CONNECTIONS=33/' \
  -e 's/^RSCTF_PROVISIONING_CONCURRENCY=4$/RSCTF_PROVISIONING_CONCURRENCY=7/' \
  "$local_checkout/deploy/.env"
printf 'RSCTF_CONTROL_DB_MAX_CONNECTIONS=21\n' >>"$local_checkout/deploy/.env"
printf 'RSCTF_WEB_DB_MAX_CONNECTIONS=26\n' >>"$local_checkout/deploy/.env"
env \
  PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  RSCTF_INSTALLER_FIXTURE="$VALID_FIXTURE" \
  RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/local-curl.log" \
  RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
  bash "$local_checkout/scripts/install.sh" \
    --image "$PINNED_IMAGE" \
    --mode local \
    --without-docker \
    --non-interactive \
    --configure-only \
    >"$TEMP_DIRECTORY/local-upgrade.out" 2>&1
grep -Fxq 'RSCTF_DB_MAX_CONNECTIONS=50' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_CONTROL_DB_MAX_CONNECTIONS=38' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_WEB_DB_MAX_CONNECTIONS=27' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_PROVISIONING_CONCURRENCY=7' "$local_checkout/deploy/.env"
upgraded_vpn_key="$(sed -n 's/^RSCTF_EVENT_VPN_CREDENTIAL_KEY=//p' "$local_checkout/deploy/.env")"
test "${#upgraded_vpn_key}" -eq 64
test "$upgraded_vpn_key" != "$local_jwt"
! grep -Fq -- "$upgraded_vpn_key" "$TEMP_DIRECTORY/local-upgrade.out"

sed -i \
  -e 's/^RSCTF_DB_MAX_CONNECTIONS=50$/RSCTF_DB_MAX_CONNECTIONS=51/' \
  -e 's/^RSCTF_CONTROL_DB_MAX_CONNECTIONS=38$/RSCTF_CONTROL_DB_MAX_CONNECTIONS=39/' \
  -e 's/^RSCTF_WEB_DB_MAX_CONNECTIONS=27$/RSCTF_WEB_DB_MAX_CONNECTIONS=28/' \
  "$local_checkout/deploy/.env"
env \
  PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  RSCTF_INSTALLER_FIXTURE="$VALID_FIXTURE" \
  RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/local-curl.log" \
  RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
  bash "$local_checkout/scripts/install.sh" \
    --image "$PINNED_IMAGE" \
    --mode local \
    --without-docker \
    --non-interactive \
    --configure-only \
    >"$TEMP_DIRECTORY/local-custom.out" 2>&1
grep -Fxq 'RSCTF_DB_MAX_CONNECTIONS=51' "$local_checkout/deploy/.env"
test "$(sed -n 's/^RSCTF_EVENT_VPN_CREDENTIAL_KEY=//p' "$local_checkout/deploy/.env")" = "$upgraded_vpn_key"
grep -Fxq 'RSCTF_CONTROL_DB_MAX_CONNECTIONS=39' "$local_checkout/deploy/.env"
grep -Fxq 'RSCTF_WEB_DB_MAX_CONNECTIONS=28' "$local_checkout/deploy/.env"

cp "$local_checkout/deploy/.env" "$TEMP_DIRECTORY/local-before-duplicate.env"
printf 'RSCTF_DB_MAX_CONNECTIONS=33\n' >>"$local_checkout/deploy/.env"
cp "$local_checkout/deploy/.env" "$TEMP_DIRECTORY/local-with-duplicate.env"
if env \
  PATH="$TEST_BIN:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
  RSCTF_INSTALLER_FIXTURE="$VALID_FIXTURE" \
  RSCTF_TEST_CURL_LOG="$TEMP_DIRECTORY/local-curl.log" \
  RSCTF_TEST_GH_LOG="$TEMP_DIRECTORY/gh.log" \
  bash "$local_checkout/scripts/install.sh" \
    --image "$PINNED_IMAGE" \
    --mode local \
    --without-docker \
    --non-interactive \
    --configure-only \
    >"$TEMP_DIRECTORY/local-duplicate.out" 2>&1; then
  printf 'installer accepted duplicate pool assignments\n' >&2
  exit 1
fi
grep -Fq 'contains duplicate RSCTF_DB_MAX_CONNECTIONS assignments' \
  "$TEMP_DIRECTORY/local-duplicate.out"
cmp "$TEMP_DIRECTORY/local-with-duplicate.env" "$local_checkout/deploy/.env"
mv "$TEMP_DIRECTORY/local-before-duplicate.env" "$local_checkout/deploy/.env"

output="$TEMP_DIRECTORY/success.out"
target="$TEMP_DIRECTORY/installed-rsctf"
RSCTF_TEST_ENV_ARGS=()
run_installer "$VALID_FIXTURE" "$target" "$output" \
  --ref v1.2.3 \
  --bundle-url "$FIXTURE_BASE" \
  --skip-attestation
grep -qx "RSCTF_IMAGE=${PINNED_IMAGE}" "$target/deploy/.env"
test "$(stat -c %a "$target/deploy/.env")" = 600
grep -Fxq 'RSCTF_BOOTSTRAP_TOKEN=' "$target/deploy/.env"
grep -Fq 'Setup token: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' "$output"
identity_key="$(sed -n 's/^RSCTF_IDENTITY_HASH_KEY=//p' "$target/deploy/.env")"
jwt="$(sed -n 's/^RSCTF_JWT_SECRET=//p' "$target/deploy/.env")"
test "${#identity_key}" -eq 64
test "$identity_key" != "$jwt"
! grep -Fq -- "$identity_key" "$output"
test "$(stat -c %a "$target/.rsctf/installation.json")" = 600
! grep -Fq -- "$identity_key" "$target/.rsctf/installation.json"
! grep -Fq -- "$jwt" "$target/.rsctf/installation.json"
python3 - "$target/.rsctf/installation.json" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    profile = json.load(f)
assert profile['generatedBy'] == 'installer'
assert profile['defaultService'] == 'rsctf'
assert set(profile['services']) == {'db', 'redis', 'rsctf'}
assert profile['services']['rsctf']['restart']
assert not profile['services']['db']['restart']
PY
grep -Fxq 'RSCTF_CHALLENGE_PROXY_SUBNET=172.31.253.0/24' "$target/deploy/.env"
grep -Fxq 'RSCTF_DOCKER_PROXY_BIND=172.31.253.1' "$target/deploy/.env"
grep -Fxq 'RSCTF_CHALLENGE_PROXY_BRIDGE=rsctf-proxy0' "$target/deploy/.env"
grep -Fxq 'RSCTF_USE_CAPTCHA=false' "$target/deploy/.env"
grep -Fxq 'RSCTF_ALLOW_COMPETITION_HISTORY_PURGE=false' "$target/deploy/.env"
grep -Fxq 'RSCTF_DB_MAX_CONNECTIONS=50' "$target/deploy/.env"
for helper in \
  compose-maintenance-cutover.sh \
  kubernetes-maintenance-cutover.sh \
  docker-proxy-firewall.sh; do
  test -x "$target/scripts/$helper"
done
grep -Fq '../scripts/compose-maintenance-cutover.sh' "$target/deploy/README.md"
! grep -Fq 'docker compose pull && docker compose up -d' "$target/deploy/README.md"
grep -Fq 'Copy the setup token shown in the first-start Docker logs.' "$output"
grep -Fq 'RSCTF FIRST-TIME SETUP' "$output"
grep -Fq 'attestation verification was explicitly skipped' "$output"
test "$(wc -l < "$TEMP_DIRECTORY/curl.log")" -eq 2
grep -c -- "--proto =https .*--proto-redir =https .*--tlsv1.2 .*--max-time 300 .*--retry-max-time 300" \
  "$TEMP_DIRECTORY/curl.log" | grep -qx 2
! find "$TEMP_DIRECTORY" -maxdepth 1 -name '.rsctf-bootstrap.*' -print -quit | grep -q .

output="$TEMP_DIRECTORY/attested.out"
target="$TEMP_DIRECTORY/attested-rsctf"
RSCTF_TEST_ENV_ARGS=(RSCTF_TEST_GH_VERIFY=1)
run_installer "$VALID_FIXTURE" "$target" "$output" \
  --ref v1.2.3 \
  --bundle-url "$FIXTURE_BASE"
grep -Fq -- '--repo dimasma0305/rsctf' "$TEMP_DIRECTORY/gh.log"
grep -Fq -- '--signer-workflow dimasma0305/rsctf/.github/workflows/worker-agent-release.yml' \
  "$TEMP_DIRECTORY/gh.log"
grep -Fq -- '--source-ref refs/tags/v1.2.3' "$TEMP_DIRECTORY/gh.log"
grep -Fq -- '--deny-self-hosted-runners' "$TEMP_DIRECTORY/gh.log"
test "$(wc -l < "$TEMP_DIRECTORY/curl.log")" -eq 3

output="$TEMP_DIRECTORY/latest.out"
target="$TEMP_DIRECTORY/latest-rsctf"
mkdir "$target"
RSCTF_TEST_ENV_ARGS=(RSCTF_TEST_GH_VERIFY=1 RSCTF_TEST_LATEST_TAG=v1.2.3)
run_installer "$VALID_FIXTURE" "$target" "$output"
test -f "$target/deploy/compose.yml"
test -f "$target/deploy/koth-reporter.Caddyfile"
test "$(stat -c %a "$target/deploy/koth-reporter.Caddyfile")" = 644
test -f "$target/deploy/event-vpn/Corefile"
grep -Fq 'releases/latest' "$TEMP_DIRECTORY/curl.log"

# A pipe must resolve the verified release even from inside an unrelated checkout.
mkdir -p "$TEMP_DIRECTORY/decoy/scripts" "$TEMP_DIRECTORY/decoy/deploy"
printf 'do not use this checkout\n' > "$TEMP_DIRECTORY/decoy/deploy/compose.yml"
(
  cd "$TEMP_DIRECTORY/decoy/scripts"
  RSCTF_TEST_PIPELINE=1 run_installer "$VALID_FIXTURE" \
    "$TEMP_DIRECTORY/piped-rsctf" "$TEMP_DIRECTORY/piped.out" --ref v1.2.3
)
test -f "$TEMP_DIRECTORY/piped-rsctf/deploy/.env"
test ! -e "$TEMP_DIRECTORY/decoy/deploy/.env"
grep -Fq -- '--source-ref refs/tags/v1.2.3' "$TEMP_DIRECTORY/gh.log"

# A download interrupted before the closing group must execute no installer code.
if head -n 400 "$BOOTSTRAP" | bash -s -- --install-dir "$TEMP_DIRECTORY/truncated" \
  > "$TEMP_DIRECTORY/truncated.out" 2>&1; then
  printf 'installer accepted a truncated script on stdin\n' >&2
  exit 1
fi
test ! -e "$TEMP_DIRECTORY/truncated"

# Hosts without a suitable gh use a pinned, checksum-checked temporary verifier.
gh_version=2.103.3
case "$(uname -m)" in x86_64) gh_arch=amd64 ;; *) gh_arch=arm64 ;; esac
gh_root="gh_${gh_version}_linux_${gh_arch}"
gh_asset="${gh_root}.tar.gz"
mkdir -p "$TEMP_DIRECTORY/gh-package/$gh_root/bin"
install -m 0755 "$SHIM" "$TEMP_DIRECTORY/gh-package/$gh_root/bin/gh"
tar -C "$TEMP_DIRECTORY/gh-package" -czf "$VALID_FIXTURE/$gh_asset" "$gh_root"
(cd "$VALID_FIXTURE" && sha256sum "$gh_asset" > "gh_${gh_version}_checksums.txt")
RSCTF_TEST_ENV_ARGS=(RSCTF_TEST_GH_VERIFY=1 "RSCTF_TEST_OLD_GH=$TEST_BIN/gh")
run_installer "$VALID_FIXTURE" "$TEMP_DIRECTORY/automatic-verifier" \
  "$TEMP_DIRECTORY/automatic-verifier.out" --ref v1.2.3
grep -Fq 'Preparing a temporary release verifier' "$TEMP_DIRECTORY/automatic-verifier.out"
grep -Fq "$gh_asset" "$TEMP_DIRECTORY/curl.log"
grep -Fq -- '--source-ref refs/tags/v1.2.3' "$TEMP_DIRECTORY/gh.log"
test ! -e "$TEMP_DIRECTORY/automatic-verifier/gh"
cp -a "$VALID_FIXTURE" "$TEMP_DIRECTORY/bad-verifier"
printf 'altered\n' > "$TEMP_DIRECTORY/bad-verifier/$gh_asset"
if run_installer "$TEMP_DIRECTORY/bad-verifier" "$TEMP_DIRECTORY/bad-verifier-target" \
  "$TEMP_DIRECTORY/bad-verifier.out" --ref v1.2.3; then
  printf 'installer executed a verifier with the wrong checksum\n' >&2
  exit 1
fi
grep -Fq 'Release verifier SHA-256 verification failed' "$TEMP_DIRECTORY/bad-verifier.out"
test ! -e "$TEMP_DIRECTORY/bad-verifier-target"

bad_target="$TEMP_DIRECTORY/bad-latest"
RSCTF_TEST_ENV_ARGS=(RSCTF_TEST_GH_VERIFY=1 RSCTF_TEST_LATEST_TAG=main)
if run_installer "$VALID_FIXTURE" "$bad_target" "$TEMP_DIRECTORY/bad-latest.out"; then
  printf 'installer accepted a mutable latest-release redirect\n' >&2
  exit 1
fi
test ! -e "$bad_target"

readonly DUPLICATE_FIXTURE="$TEMP_DIRECTORY/duplicate-fixture"
cp -a "$VALID_FIXTURE" "$DUPLICATE_FIXTURE"
checksum_line="$(< "$DUPLICATE_FIXTURE/SHA256SUMS")"
printf '%s\n' "$checksum_line" >> "$DUPLICATE_FIXTURE/SHA256SUMS"
RSCTF_TEST_ENV_ARGS=()
if run_installer "$DUPLICATE_FIXTURE" "$TEMP_DIRECTORY/duplicate-target" \
  "$TEMP_DIRECTORY/duplicate.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer accepted duplicate deployment checksums\n' >&2
  exit 1
fi
test ! -e "$TEMP_DIRECTORY/duplicate-target"

readonly MANY_ENTRIES_FIXTURE="$TEMP_DIRECTORY/many-entries-fixture"
many_entries_package="$TEMP_DIRECTORY/many-entries-package"
mkdir -p "$MANY_ENTRIES_FIXTURE" "$many_entries_package"
tar -xzf "$VALID_FIXTURE/rsctf-deployment-bundle.tar.gz" -C "$many_entries_package"
for ((entry_index = 0; entry_index < 1100; entry_index += 1)); do
  : > "$many_entries_package/rsctf/deploy/empty-${entry_index}"
done
tar -C "$many_entries_package" \
  -czf "$MANY_ENTRIES_FIXTURE/rsctf-deployment-bundle.tar.gz" rsctf
(
  cd "$MANY_ENTRIES_FIXTURE"
  sha256sum rsctf-deployment-bundle.tar.gz > SHA256SUMS
)
if run_installer "$MANY_ENTRIES_FIXTURE" "$TEMP_DIRECTORY/many-entries-target" \
  "$TEMP_DIRECTORY/many-entries.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer accepted an archive with excessive zero-size entries\n' >&2
  exit 1
fi
grep -Fq 'contains more than 1024 entries' "$TEMP_DIRECTORY/many-entries.out"
test ! -e "$TEMP_DIRECTORY/many-entries-target"

readonly LARGE_STREAM_FIXTURE="$TEMP_DIRECTORY/large-stream-fixture"
large_stream_package="$TEMP_DIRECTORY/large-stream-package"
mkdir -p "$LARGE_STREAM_FIXTURE" "$large_stream_package"
tar -xzf "$VALID_FIXTURE/rsctf-deployment-bundle.tar.gz" -C "$large_stream_package"
truncate -s 135000000 "$large_stream_package/rsctf/deploy/oversized-zero-file"
tar -C "$large_stream_package" \
  -czf "$LARGE_STREAM_FIXTURE/rsctf-deployment-bundle.tar.gz" rsctf
(
  cd "$LARGE_STREAM_FIXTURE"
  sha256sum rsctf-deployment-bundle.tar.gz > SHA256SUMS
)
if run_installer "$LARGE_STREAM_FIXTURE" "$TEMP_DIRECTORY/large-stream-target" \
  "$TEMP_DIRECTORY/large-stream.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer accepted an oversized decompressed tar stream\n' >&2
  exit 1
fi
grep -Fq 'exceeds 128 MiB as a decompressed tar stream' \
  "$TEMP_DIRECTORY/large-stream.out"
test ! -e "$TEMP_DIRECTORY/large-stream-target"

readonly LINK_FIXTURE="$TEMP_DIRECTORY/link-fixture"
make_fixture "$LINK_FIXTURE"
link_package="$TEMP_DIRECTORY/link-package"
mkdir -p "$link_package/rsctf/deploy" "$link_package/rsctf/scripts"
ln -s /etc/passwd "$link_package/rsctf/deploy/release.env"
install -m 0644 "$REPOSITORY_ROOT/deploy/compose.yml" "$link_package/rsctf/deploy/compose.yml"
install -m 0755 "$REPOSITORY_ROOT/scripts/install.sh" "$link_package/rsctf/scripts/install.sh"
tar -C "$link_package" -czf "$LINK_FIXTURE/rsctf-deployment-bundle.tar.gz" rsctf
(
  cd "$LINK_FIXTURE"
  sha256sum rsctf-deployment-bundle.tar.gz > SHA256SUMS
)
if run_installer "$LINK_FIXTURE" "$TEMP_DIRECTORY/link-target" \
  "$TEMP_DIRECTORY/link.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer accepted a symlink in the deployment archive\n' >&2
  exit 1
fi
test ! -e "$TEMP_DIRECTORY/link-target"

readonly WRONG_ROOT_FIXTURE="$TEMP_DIRECTORY/wrong-root-fixture"
make_fixture "$WRONG_ROOT_FIXTURE"
wrong_package="$TEMP_DIRECTORY/wrong-package"
mkdir -p "$wrong_package/not-rsctf/deploy" "$wrong_package/not-rsctf/scripts"
install -m 0644 "$REPOSITORY_ROOT/deploy/compose.yml" \
  "$wrong_package/not-rsctf/deploy/compose.yml"
install -m 0755 "$REPOSITORY_ROOT/scripts/install.sh" \
  "$wrong_package/not-rsctf/scripts/install.sh"
printf 'RSCTF_RELEASE_VERSION=v1.2.3\nRSCTF_RELEASE_IMAGE=%s\n' "$PINNED_IMAGE" \
  > "$wrong_package/not-rsctf/deploy/release.env"
tar -C "$wrong_package" -czf "$WRONG_ROOT_FIXTURE/rsctf-deployment-bundle.tar.gz" \
  not-rsctf
(
  cd "$WRONG_ROOT_FIXTURE"
  sha256sum rsctf-deployment-bundle.tar.gz > SHA256SUMS
)
if run_installer "$WRONG_ROOT_FIXTURE" "$TEMP_DIRECTORY/wrong-root-target" \
  "$TEMP_DIRECTORY/wrong-root.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer accepted an archive outside the rsctf root\n' >&2
  exit 1
fi
test ! -e "$TEMP_DIRECTORY/wrong-root-target"

mkdir "$TEMP_DIRECTORY/nonempty-target"
printf 'preserve me\n' > "$TEMP_DIRECTORY/nonempty-target/user-file"
if run_installer "$VALID_FIXTURE" "$TEMP_DIRECTORY/nonempty-target" \
  "$TEMP_DIRECTORY/nonempty.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE" --skip-attestation; then
  printf 'installer overwrote a non-empty target\n' >&2
  exit 1
fi
grep -qx 'preserve me' "$TEMP_DIRECTORY/nonempty-target/user-file"

RSCTF_TEST_ENV_ARGS=(RSCTF_TEST_GH_VERIFY=0)
if run_installer "$VALID_FIXTURE" "$TEMP_DIRECTORY/unattested-target" \
  "$TEMP_DIRECTORY/unattested.out" --ref v1.2.3 --bundle-url "$FIXTURE_BASE"; then
  printf 'installer accepted a failed artifact attestation\n' >&2
  exit 1
fi
test ! -e "$TEMP_DIRECTORY/unattested-target"

printf 'Deployment installer bootstrap tests passed.\n'
