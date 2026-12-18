#!/usr/bin/env bash
# Guided Docker installer for rsctf.

# Parse the complete script before doing any work, including when curl feeds stdin.
{
set -Eeuo pipefail
IFS=$'\n\t'

readonly REPOSITORY="dimasma0305/rsctf"
readonly RELEASES_URL="https://github.com/${REPOSITORY}/releases"
readonly RELEASE_WORKFLOW="${REPOSITORY}/.github/workflows/worker-agent-release.yml"
readonly DEPLOYMENT_ASSET="rsctf-deployment-bundle.tar.gz"
readonly CHECKSUM_ASSET="SHA256SUMS"
readonly ATTESTATION_ASSET="rsctf-worker-agent-attestation.json"
readonly GH_VERSION="2.103.3"
ATTESTATION_CLI=gh

ORIGINAL_ARGS=("$@")
MODE=""
DOMAIN=""
PUBLIC_URL=""
HTTP_PORT="8080"
HTTP_BIND_IP="127.0.0.1"
TRUSTED_PROXY_CIDRS=""
PUBLIC_ENTRY=""
RSCTF_IMAGE="${RSCTF_IMAGE:-}"
INSTALL_DIR="${RSCTF_INSTALL_DIR:-}"
GIT_REF="${RSCTF_REF:-}"
BUNDLE_URL="${RSCTF_BUNDLE_URL:-}"
BUNDLE_URL=${BUNDLE_URL%/}
SKIP_ATTESTATION=0
HEALTH_TIMEOUT="180"
DOCKER_BACKEND=-1
AD_VPN=0
NON_INTERACTIVE=0
CONFIGURE_ONLY=0
DOCTOR_ONLY=0
ADVANCED=0
DOWNLOAD_ONLY=0
INSTALL_DOCKER=0
INSTALL_STARTED_AT=$(date -u +%Y-%m-%dT%H:%M:%SZ)

if [[ -t 1 ]]; then
  BOLD=$'\033[1m'
  GREEN=$'\033[32m'
  YELLOW=$'\033[33m'
  RED=$'\033[31m'
  RESET=$'\033[0m'
else
  BOLD=""
  GREEN=""
  YELLOW=""
  RED=""
  RESET=""
fi

info() { printf '%s==>%s %s\n' "$GREEN" "$RESET" "$*"; }
warn() { printf '%sWarning:%s %s\n' "$YELLOW" "$RESET" "$*" >&2; }
die() { printf '%sError:%s %s\n' "$RED" "$RESET" "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Install rsctf with Docker Compose.

Usage:
  scripts/install.sh [options]

Modes:
  --mode local          Plain HTTP bound to localhost (default)
  --mode caddy          Public Caddy proxy with automatic HTTPS
  --mode proxy          Run behind an existing reverse proxy
  --advanced            Show port, proxy, Docker challenge and VPN choices

Options:
  --domain HOST         Public hostname (required for Caddy mode)
  --public-url URL      Canonical browser URL (required for proxy mode unless
                        --domain is supplied)
  --port PORT           Host HTTP port for rsctf (default: 8080)
  --bind ADDRESS        Host bind IPv4 address (default: 127.0.0.1)
  --trusted-proxy-cidrs CIDRS
                        Comma-separated proxy CIDRs allowed to set client IPs
  --with-docker         Enable Docker-backed challenge containers
  --without-docker      Explicitly keep the challenge backend disabled
  --with-ad-vpn         Enable A&D WireGuard + SSH (implies --with-docker)
  --public-entry HOST   Public DNS name or IPv4 address for challenge/VPN ports
  --image IMAGE         Explicit server image override. Verified release bundles
                        supply an immutable image digest automatically.
  --timeout SECONDS     Health-check wait limit (default: 180)
  --configure-only      Write/validate deploy/.env without starting containers
  --doctor              Check this host and configuration, then exit
  --install-docker      Install Docker with its official Linux installer if missing
  --download-only       Download and verify a release bundle without configuring it
  --non-interactive     Use flags and safe defaults; never prompt
  --yes                 Alias for --non-interactive

Release bootstrap options:
  --install-dir PATH    Deployment-bundle destination (default: ./rsctf)
  --bundle-url URL      HTTPS asset directory for an approved release mirror;
                        requires --ref
  --ref vX.Y.Z          Install this strict release tag (default: latest release)
  --skip-attestation    Verify HTTPS and SHA-256 only. This weakens release
                        authenticity and is not recommended.
  -h, --help            Show this help

Examples:
  ./scripts/install.sh
  ./scripts/install.sh --mode caddy --domain ctf.example.com --with-docker
  ./scripts/install.sh --mode proxy --public-url https://ctf.example.com \
    --trusted-proxy-cidrs 127.0.0.1/32 --with-docker --non-interactive
  ./scripts/install.sh --doctor
EOF
}

need_value() {
  [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"
}

while (($#)); do
  case "$1" in
    --mode) need_value "$1" "${2:-}"; MODE=$2; shift 2 ;;
    --mode=*) MODE=${1#*=}; shift ;;
    --domain) need_value "$1" "${2:-}"; DOMAIN=$2; shift 2 ;;
    --domain=*) DOMAIN=${1#*=}; shift ;;
    --public-url) need_value "$1" "${2:-}"; PUBLIC_URL=$2; shift 2 ;;
    --public-url=*) PUBLIC_URL=${1#*=}; shift ;;
    --port) need_value "$1" "${2:-}"; HTTP_PORT=$2; shift 2 ;;
    --port=*) HTTP_PORT=${1#*=}; shift ;;
    --bind) need_value "$1" "${2:-}"; HTTP_BIND_IP=$2; shift 2 ;;
    --bind=*) HTTP_BIND_IP=${1#*=}; shift ;;
    --trusted-proxy-cidrs) need_value "$1" "${2:-}"; TRUSTED_PROXY_CIDRS=$2; shift 2 ;;
    --trusted-proxy-cidrs=*) TRUSTED_PROXY_CIDRS=${1#*=}; shift ;;
    --public-entry) need_value "$1" "${2:-}"; PUBLIC_ENTRY=$2; shift 2 ;;
    --public-entry=*) PUBLIC_ENTRY=${1#*=}; shift ;;
    --image) need_value "$1" "${2:-}"; RSCTF_IMAGE=$2; shift 2 ;;
    --image=*) RSCTF_IMAGE=${1#*=}; shift ;;
    --timeout) need_value "$1" "${2:-}"; HEALTH_TIMEOUT=$2; shift 2 ;;
    --timeout=*) HEALTH_TIMEOUT=${1#*=}; shift ;;
    --install-dir) need_value "$1" "${2:-}"; INSTALL_DIR=$2; shift 2 ;;
    --install-dir=*) INSTALL_DIR=${1#*=}; shift ;;
    --bundle-url) need_value "$1" "${2:-}"; BUNDLE_URL=${2%/}; shift 2 ;;
    --bundle-url=*) BUNDLE_URL=${1#*=}; BUNDLE_URL=${BUNDLE_URL%/}; shift ;;
    --ref) need_value "$1" "${2:-}"; GIT_REF=$2; shift 2 ;;
    --ref=*) GIT_REF=${1#*=}; shift ;;
    --skip-attestation) SKIP_ATTESTATION=1; shift ;;
    --with-docker) DOCKER_BACKEND=1; shift ;;
    --without-docker) DOCKER_BACKEND=0; shift ;;
    --with-ad-vpn) AD_VPN=1; DOCKER_BACKEND=1; shift ;;
    --configure-only|--no-start) CONFIGURE_ONLY=1; shift ;;
    --doctor) DOCTOR_ONLY=1; NON_INTERACTIVE=1; shift ;;
    --advanced) ADVANCED=1; shift ;;
    --download-only) DOWNLOAD_ONLY=1; shift ;;
    --install-docker) INSTALL_DOCKER=1; shift ;;
    --non-interactive|--yes) NON_INTERACTIVE=1; shift ;;
    -h|--help) usage; exit 0 ;;
    --) shift; break ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
done

[[ $# -eq 0 ]] || die "unexpected positional argument: $1"

preflight_tools() {
  if ! command -v docker >/dev/null 2>&1; then
    guide_docker_install
  fi
  command -v docker >/dev/null 2>&1 \
    || die "Docker is not installed. Install Docker Engine with the Compose plugin, then run this command again: https://docs.docker.com/engine/install/"
  docker compose version >/dev/null 2>&1 \
    || die "Docker Compose v2 is missing. Install the Compose plugin, then run this command again: https://docs.docker.com/compose/install/"
  if [[ $CONFIGURE_ONLY -eq 0 ]]; then
    docker info >/dev/null 2>&1 \
      || die "Cannot connect to Docker. Start Docker and check that 'docker info' works for this user, then run this command again."
  fi
}

configure_patch_builder() {
  # The profile is installed on the Docker host by the normal installer; the
  # application never receives permission to alter host AppArmor policy.
  local options profile
  options=$(docker info --format '{{json .SecurityOptions}}') || return 1
  [[ "$options" == *name=apparmor* ]] || return 0
  profile="$DEPLOY_DIR/apparmor/rsctf-patch-builder"
  [[ -f "$profile" ]] || die "The deployment bundle is missing the patch builder AppArmor profile."
  command -v apparmor_parser >/dev/null || die "Install the AppArmor 4 userspace tools before starting this Docker installation."
  if [[ $EUID -eq 0 ]]; then
    install -m 0644 "$profile" /etc/apparmor.d/rsctf-patch-builder
    apparmor_parser -r /etc/apparmor.d/rsctf-patch-builder \
      || die "Could not load the scoped patch builder profile; no AppArmor settings were disabled."
  else
    command -v sudo >/dev/null || die "The scoped patch builder AppArmor profile needs administrator access."
    sudo install -m 0644 "$profile" /etc/apparmor.d/rsctf-patch-builder
    sudo apparmor_parser -r /etc/apparmor.d/rsctf-patch-builder \
      || die "Could not load the scoped patch builder profile; no AppArmor settings were disabled."
  fi
}

guide_docker_install() {
  local answer script
  [[ "$(uname -s)" == Linux ]] || die "Install Docker Desktop from https://www.docker.com/products/docker-desktop/ and run this command again."
  if [[ $INSTALL_DOCKER -eq 0 && $NON_INTERACTIVE -eq 0 ]]; then
    printf '\nDocker is needed to run RSCTF.\n'
    printf 'The official Docker installer can install it. This needs administrator access.\n'
    if read -r -p 'Install Docker now? [y/N] ' answer </dev/tty && [[ "$answer" =~ ^[Yy]([Ee][Ss])?$ ]]; then
      INSTALL_DOCKER=1
    fi
  fi
  [[ $INSTALL_DOCKER -eq 1 ]] || die "Docker is not installed. Install it at https://docs.docker.com/engine/install/ or rerun with --install-docker."
  command -v curl >/dev/null || die "Install curl first, then try again."
  if [[ $EUID -ne 0 ]]; then command -v sudo >/dev/null || die "Ask an administrator to install Docker: https://docs.docker.com/engine/install/"; fi
  script=$(mktemp)
  if ! release_curl --max-filesize 1048576 -o "$script" https://get.docker.com; then
    rm -f -- "$script"
    die "Could not download the Docker installer. Check your internet connection and try again."
  fi
  if [[ $EUID -eq 0 ]]; then
    sh "$script" || { rm -f -- "$script"; die "Docker installation failed. See the message above, then try again."; }
  else
    sudo sh "$script" || { rm -f -- "$script"; die "Docker installation failed. See the message above, then try again."; }
  fi
  rm -f -- "$script"
  if ! docker info >/dev/null 2>&1; then
    die "Docker is installed. Start it and give your user Docker access (https://docs.docker.com/engine/install/linux-postinstall/), then run this installer again."
  fi
}

unset CDPATH
SCRIPT_DIR=""
REPO_ROOT=""
if [[ -n "${BASH_SOURCE[0]:-}" ]]; then
  SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" 2>/dev/null && pwd) || SCRIPT_DIR=""
  if [[ -n "$SCRIPT_DIR" ]]; then
    REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." 2>/dev/null && pwd) || REPO_ROOT=""
  fi
fi

release_curl() {
  curl --disable \
    --fail \
    --silent \
    --show-error \
    --location \
    --proto '=https' \
    --proto-redir '=https' \
    --tlsv1.2 \
    --connect-timeout 15 \
    --max-time 300 \
    --retry-max-time 300 \
    --speed-limit 1024 \
    --speed-time 30 \
    --retry 5 \
    --retry-all-errors \
    --retry-delay 2 \
    "$@"
}

resolve_release_version() {
  if [[ -n "$GIT_REF" ]]; then
    [[ "$GIT_REF" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] \
      || die "--ref must have the strict form vX.Y.Z; branches and mutable refs are not accepted"
    printf '%s\n' "$GIT_REF"
    return
  fi

  [[ -z "$BUNDLE_URL" ]] \
    || die "--bundle-url requires an explicit strict --ref vX.Y.Z"
  local latest_url latest_prefix
  latest_url="$(release_curl \
    --output /dev/null \
    --max-filesize 1048576 \
    --write-out '%{url_effective}' \
    "${RELEASES_URL}/latest")" \
    || die "could not resolve the latest rsctf release"
  latest_prefix="${RELEASES_URL}/tag/"
  [[ "$latest_url" == "${latest_prefix}"* ]] \
    || die "the latest release redirected to an unexpected URL"
  latest_url=${latest_url#"$latest_prefix"}
  [[ "$latest_url" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] \
    || die "the latest rsctf release does not have a strict vX.Y.Z tag"
  printf '%s\n' "$latest_url"
}

download_release_asset() {
  local base=$1 asset=$2 destination=$3 maximum_bytes=$4
  release_curl \
    --output "$destination" \
    --max-filesize "$maximum_bytes" \
    "${base}/${asset}"
}

verify_deployment_checksum() {
  local checksum_file=$1 archive=$2 expected_hash="" checksum_matches=0 line hash name actual_hash
  while IFS= read -r line || [[ -n "$line" ]]; do
    if ((${#line} >= 66)); then
      hash=${line:0:64}
      name=${line:64}
      if [[ "$hash" =~ ^[0-9A-Fa-f]{64}$ && "$name" == "  ${DEPLOYMENT_ASSET}" ]]; then
        expected_hash=${hash,,}
        ((checksum_matches += 1))
      fi
    fi
  done < "$checksum_file"
  [[ $checksum_matches -eq 1 ]] \
    || die "${CHECKSUM_ASSET} must contain exactly one checksum for ${DEPLOYMENT_ASSET}"
  actual_hash="$(sha256sum "$archive")"
  actual_hash=${actual_hash%% *}
  actual_hash=${actual_hash,,}
  [[ "$actual_hash" == "$expected_hash" ]] \
    || die "SHA-256 verification failed for ${DEPLOYMENT_ASSET}"
}

validate_deployment_archive() {
  local archive=$1 list_file=$2 verbose_file=$3 entry required uncompressed_bytes
  local raw_stream_bytes entry_count=0

  raw_stream_bytes="$(
    set +o pipefail
    gzip -cd -- "$archive" 2>/dev/null \
      | head -c 134217729 \
      | wc -c \
      | awk '{ print $1 }'
  )"
  [[ "$raw_stream_bytes" =~ ^[0-9]+$ && $raw_stream_bytes -le 134217728 ]] \
    || die "the deployment bundle exceeds 128 MiB as a decompressed tar stream"

  LC_ALL=C tar -tzf "$archive" > "$list_file" \
    || die "the deployment bundle is not a valid gzip-compressed tar archive"
  LC_ALL=C tar -tvzf "$archive" > "$verbose_file" \
    || die "deployment bundle metadata cannot be read"

  while IFS= read -r entry || [[ -n "$entry" ]]; do
    case "${entry:0:1}" in
      - | d) ;;
      *) die "the deployment bundle contains a link or unsupported entry type" ;;
    esac
  done < "$verbose_file"

  uncompressed_bytes=$(awk '
    $3 !~ /^[0-9]+$/ { exit 1 }
    { total += $3; if (total > 134217728) exit 2 }
    END { print total + 0 }
  ' "$verbose_file") \
    || die "the deployment bundle has invalid sizes or exceeds 128 MiB uncompressed"
  [[ "$uncompressed_bytes" =~ ^[0-9]+$ && $uncompressed_bytes -le 134217728 ]] \
    || die "the deployment bundle exceeds 128 MiB uncompressed"

  while IFS= read -r entry || [[ -n "$entry" ]]; do
    ((entry_count += 1))
    ((entry_count <= 1024)) \
      || die "the deployment bundle contains more than 1024 entries"
    [[ "$entry" =~ ^rsctf(/([A-Za-z0-9._-]+))*/*$ ]] \
      || die "the deployment bundle contains an unsafe path"
    case "/${entry%/}/" in
      */../* | */./*) die "the deployment bundle contains a traversal path" ;;
    esac
  done < "$list_file"

  for required in \
    rsctf/scripts/install.sh \
    rsctf/scripts/compose-maintenance-cutover.sh \
    rsctf/scripts/kubernetes-maintenance-cutover.sh \
    rsctf/scripts/docker-proxy-firewall.sh \
    rsctf/deploy/compose.yml \
    rsctf/deploy/compose.event-vpn-ingress.yml \
    rsctf/deploy/event-vpn/Corefile \
    rsctf/deploy/release.env; do
    [[ $(grep -Fxc -- "$required" "$list_file") -eq 1 ]] \
      || die "the deployment bundle must contain exactly one ${required}"
  done
}

attestation_cli_supported() {
  local help option
  help=$("$ATTESTATION_CLI" attestation verify --help 2>&1) || return 1
  for option in --bundle --deny-self-hosted-runners --hostname --repo --signer-workflow --source-ref; do
    grep -q -- "$option" <<< "$help" || return 1
  done
}

prepare_attestation_cli() {
  local directory=$1 architecture asset archive checksums expected actual member
  if attestation_cli_supported; then return; fi
  case "$(uname -s):$(uname -m)" in
    Linux:x86_64) architecture=amd64 ;;
    Linux:aarch64|Linux:arm64) architecture=arm64 ;;
    *) die "Automatic release verification supports Linux AMD64 and ARM64. Install a current GitHub CLI on this host, then retry." ;;
  esac
  info "Preparing a temporary release verifier"
  asset="gh_${GH_VERSION}_linux_${architecture}.tar.gz"
  archive="$directory/$asset"
  checksums="$directory/gh-checksums.txt"
  local base="https://github.com/cli/cli/releases/download/v${GH_VERSION}"
  download_release_asset "$base" "$asset" "$archive" 67108864
  download_release_asset "$base" "gh_${GH_VERSION}_checksums.txt" "$checksums" 1048576
  expected=$(awk -v name="$asset" '
    $2 == name && length($1) == 64 && $1 ~ /^[0-9A-Fa-f]+$/ {count++; hash=$1}
    END {if (count != 1) exit 1; print hash}
  ' "$checksums") || die "The release verifier has no unique SHA-256 checksum."
  actual=$(sha256sum "$archive")
  actual=${actual%% *}
  [[ "${actual,,}" == "${expected,,}" ]] || die "Release verifier SHA-256 verification failed."
  member="gh_${GH_VERSION}_linux_${architecture}/bin/gh"
  LC_ALL=C tar -tvzf "$archive" "$member" | awk '
    {count++; if (substr($1,1,1) != "-" || $3 !~ /^[0-9]+$/ || $3 > 67108864) exit 1}
    END {if (count != 1) exit 1}
  ' || die "The release verifier archive has an invalid executable."
  tar -xzOf "$archive" "$member" > "$directory/gh"
  chmod 0700 "$directory/gh"
  ATTESTATION_CLI="$directory/gh"
  attestation_cli_supported || die "The downloaded release verifier cannot verify the required publisher policy."
}

bootstrap_bundle() {
  local version target_input target_parent target_name target temporary download_base
  local archive checksum_file attestation_file extract_root installed
  local archive_list archive_verbose required_option

  if [[ $DOCTOR_ONLY -eq 0 && $DOWNLOAD_ONLY -eq 0 ]]; then preflight_tools; fi

  for required_option in awk basename chmod curl dirname find grep gzip head mkdir mktemp mv rm sha256sum tar uname wc; do
    command -v "$required_option" >/dev/null 2>&1 \
      || die "required bootstrap command is missing: ${required_option}"
  done

  version="$(resolve_release_version)"
  if [[ -n "$BUNDLE_URL" ]]; then
    [[ "$BUNDLE_URL" == https://* && "$BUNDLE_URL" != *[[:space:]]* ]] \
      || die "--bundle-url must be an HTTPS asset-directory URL without whitespace"
    download_base=$BUNDLE_URL
  else
    download_base="${RELEASES_URL}/download/${version}"
  fi

  target_input=${INSTALL_DIR:-"$PWD/rsctf"}
  target_name=$(basename -- "$target_input")
  [[ -n "$target_name" && "$target_name" != . && "$target_name" != .. ]] \
    || die "--install-dir must name a deployment directory"
  target_parent=$(dirname -- "$target_input")
  mkdir -p -- "$target_parent"
  target_parent=$(cd -P -- "$target_parent" && pwd)
  target="${target_parent}/${target_name}"
  if [[ -e "$target" || -L "$target" ]]; then
    [[ -d "$target" && ! -L "$target" ]] \
      || die "the installation target exists but is not a real directory: ${target}"
    [[ -z "$(find "$target" -mindepth 1 -maxdepth 1 -print -quit)" ]] \
      || die "the installation target is not empty: ${target}"
  fi

  temporary="$(mktemp -d "${target_parent}/.rsctf-bootstrap.XXXXXXXX")"
  trap 'rm -rf -- "$temporary"' EXIT
  archive="${temporary}/${DEPLOYMENT_ASSET}"
  checksum_file="${temporary}/${CHECKSUM_ASSET}"
  attestation_file="${temporary}/${ATTESTATION_ASSET}"
  archive_list="${temporary}/archive-list.txt"
  archive_verbose="${temporary}/archive-verbose.txt"
  extract_root="${temporary}/extract"
  mkdir -m 0700 "$extract_root"
  if [[ $SKIP_ATTESTATION -eq 0 ]]; then prepare_attestation_cli "$temporary"; fi

  info "Downloading verified rsctf release ${version} into ${target}"
  download_release_asset "$download_base" "$DEPLOYMENT_ASSET" "$archive" 33554432
  download_release_asset "$download_base" "$CHECKSUM_ASSET" "$checksum_file" 1048576
  if [[ $SKIP_ATTESTATION -eq 0 ]]; then
    download_release_asset "$download_base" "$ATTESTATION_ASSET" "$attestation_file" 16777216
  fi
  verify_deployment_checksum "$checksum_file" "$archive"

  if [[ $SKIP_ATTESTATION -eq 0 ]]; then
    "$ATTESTATION_CLI" attestation verify \
      "$archive" \
      --bundle "$attestation_file" \
      --hostname github.com \
      --repo "$REPOSITORY" \
      --signer-workflow "$RELEASE_WORKFLOW" \
      --source-ref "refs/tags/${version}" \
      --deny-self-hosted-runners \
      >/dev/null \
      || die "deployment-bundle artifact attestation verification failed"
  else
    warn "GitHub artifact attestation verification was explicitly skipped; only HTTPS and SHA-256 were verified"
  fi

  validate_deployment_archive "$archive" "$archive_list" "$archive_verbose"
  tar --no-same-owner --no-same-permissions -xzf "$archive" -C "$extract_root"
  installed="${extract_root}/rsctf"
  for helper in \
    install.sh \
    compose-maintenance-cutover.sh \
    kubernetes-maintenance-cutover.sh \
    docker-proxy-firewall.sh; do
    [[ -f "$installed/scripts/$helper" && ! -L "$installed/scripts/$helper" ]] \
      || die "the extracted deployment helper scripts/$helper is not a regular file"
    chmod 0755 "$installed/scripts/$helper"
  done
  # This verified, non-secret route configuration is read by a proxy that
  # drops DAC_OVERRIDE. A restrictive caller umask must not make it unreadable
  # to the container UID. Older release bundles do not contain this file.
  if [[ -e "$installed/deploy/koth-reporter.Caddyfile" ]]; then
    [[ -f "$installed/deploy/koth-reporter.Caddyfile" && ! -L "$installed/deploy/koth-reporter.Caddyfile" ]] \
      || die "the reporter configuration is not a regular file"
    chmod 0644 "$installed/deploy/koth-reporter.Caddyfile"
  fi

  mv -T -- "$installed" "$target" \
    || die "could not atomically install the verified deployment bundle"
  rm -rf -- "$temporary"
  trap - EXIT
  if [[ $DOWNLOAD_ONLY -eq 1 ]]; then
    info "Verified release ${version} downloaded to ${target}"
    exit 0
  fi
  exec "$target/scripts/install.sh" "${ORIGINAL_ARGS[@]}"
}

if [[ $DOWNLOAD_ONLY -eq 1 || -z "$REPO_ROOT" || ! -f "$REPO_ROOT/deploy/compose.yml" ]]; then
  bootstrap_bundle
fi

readonly REPO_ROOT
readonly DEPLOY_DIR="$REPO_ROOT/deploy"
readonly ENV_FILE="$DEPLOY_DIR/.env"

load_release_metadata() {
  local file="$DEPLOY_DIR/release.env" version image version_count image_count
  [[ -f "$file" && ! -L "$file" ]] || return 0
  version_count=$(grep -c '^RSCTF_RELEASE_VERSION=' "$file" || true)
  image_count=$(grep -c '^RSCTF_RELEASE_IMAGE=' "$file" || true)
  [[ $version_count -eq 1 && $image_count -eq 1 ]] \
    || die "deploy/release.env must contain exactly one release version and image"
  version=$(awk -F= '/^RSCTF_RELEASE_VERSION=/{print substr($0, index($0, "=") + 1)}' "$file")
  image=$(awk -F= '/^RSCTF_RELEASE_IMAGE=/{print substr($0, index($0, "=") + 1)}' "$file")
  [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] \
    || die "deploy/release.env contains an invalid release version"
  [[ "$image" =~ ^ghcr\.io/dimasma0305/rsctf@sha256:[0-9a-f]{64}$ ]] \
    || die "deploy/release.env does not pin the official image by SHA-256 digest"
  if [[ -z "$RSCTF_IMAGE" ]]; then
    RSCTF_IMAGE=$image
  fi
}

load_release_metadata

compose() {
  (cd "$DEPLOY_DIR" && docker compose "$@")
}

env_get() {
  local key=$1 file=${2:-$ENV_FILE}
  [[ -f "$file" ]] || return 0
  awk -v key="$key" 'index($0, key "=") == 1 { print substr($0, length(key) + 2); exit }' "$file"
}

env_has() {
  local key=$1
  [[ -f "$ENV_FILE" ]] && grep -q "^${key}=" "$ENV_FILE"
}

random_hex() {
  local bytes=$1
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "$bytes"
  else
    od -An -N "$bytes" -tx1 /dev/urandom | tr -d ' \n'
  fi
}

ask_yes_no() {
  local question=$1 default=$2 answer suffix
  if [[ "$default" == "yes" ]]; then suffix="[Y/n]"; else suffix="[y/N]"; fi
  read -r -u 3 -p "$question $suffix " answer
  answer=${answer:-$default}
  [[ "$answer" =~ ^[Yy]([Ee][Ss])?$ ]]
}

prompt_configuration() {
  [[ -r /dev/tty ]] || die "interactive setup needs a terminal; use --non-interactive with flags"
  exec 3</dev/tty
  printf '\n%srsctf setup%s\n' "$BOLD" "$RESET"
  if [[ -z "$MODE" && $ADVANCED -eq 0 ]]; then
    printf 'How would you like to use rsctf?\n'
    printf '  1) Try locally (http://localhost:%s)\n' "$HTTP_PORT"
    printf '  2) Public server (automatic HTTPS)\n'
    printf '  3) Advanced setup (proxy, ports, Docker challenges and VPN)\n'
    local profile
    read -r -u 3 -p 'Choice [1]: ' profile
    case "${profile:-1}" in
      1) MODE=local ;;
      2) MODE=caddy ;;
      3) ADVANCED=1 ;;
      *) die "choose 1, 2, or 3" ;;
    esac
  fi
  if [[ -z "$MODE" ]]; then
    printf 'Choose how browsers will reach rsctf:\n'
    printf '  1) Local HTTP (localhost only)\n'
    printf '  2) Caddy automatic HTTPS (recommended for a public server)\n'
    printf '  3) Existing reverse proxy\n'
    local choice
    read -r -u 3 -p 'Mode [1]: ' choice
    case "${choice:-1}" in
      1) MODE=local ;;
      2) MODE=caddy ;;
      3) MODE=proxy ;;
      *) die "choose 1, 2, or 3" ;;
    esac
  fi

  if [[ "$MODE" == "caddy" && -z "$DOMAIN" ]]; then
    read -r -u 3 -p 'Public domain (DNS must point to this server): ' DOMAIN
  elif [[ "$MODE" == "proxy" && -z "$PUBLIC_URL" && -z "$DOMAIN" ]]; then
    read -r -u 3 -p 'Public URL (for example https://ctf.example.com): ' PUBLIC_URL
  fi
  if [[ "$MODE" == "proxy" && -z "$TRUSTED_PROXY_CIDRS" ]]; then
    read -r -u 3 -p 'Trusted proxy CIDR(s), comma-separated (blank trusts none): ' TRUSTED_PROXY_CIDRS
  elif [[ "$MODE" == "local" && $ADVANCED -eq 1 ]]; then
    local entered_port
    read -r -u 3 -p "Local HTTP port [$HTTP_PORT]: " entered_port
    HTTP_PORT=${entered_port:-$HTTP_PORT}
  fi

  if [[ $ADVANCED -eq 1 && $DOCKER_BACKEND -lt 0 ]]; then
    if ask_yes_no 'Enable Docker-backed challenge containers? (Docker socket grants host-level control)' no; then
      DOCKER_BACKEND=1
    else
      DOCKER_BACKEND=0
    fi
  fi

  if [[ $ADVANCED -eq 1 && $DOCKER_BACKEND -eq 1 && $AD_VPN -eq 0 ]] \
    && ask_yes_no 'Enable the Attack-Defense WireGuard VPN and SSH bastion?' no; then
    AD_VPN=1
  fi

  if [[ $DOCKER_BACKEND -eq 1 && -z "$PUBLIC_ENTRY" && -z "$DOMAIN" ]]; then
    local default_entry=${DOMAIN:-localhost}
    local entered_entry
    read -r -u 3 -p "Public host/IP for challenge ports [$default_entry]: " entered_entry
    PUBLIC_ENTRY=${entered_entry:-$default_entry}
  fi
  exec 3<&-
}

validate_port() {
  local value=$1 label=$2
  if [[ ! "$value" =~ ^[0-9]+$ ]] || ((value < 1 || value > 65535)); then
    die "$label must be an integer from 1 to 65535"
  fi
}

valid_public_url() {
  [[ "$1" =~ ^https?://[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?(:[0-9]{1,5})?/?$ ]]
}

validate_inputs() {
  case "$MODE" in local|caddy|proxy) ;; *) die "--mode must be local, caddy, or proxy" ;; esac
  validate_port "$HTTP_PORT" "HTTP port"
  validate_port "$HEALTH_TIMEOUT" "timeout"
  [[ "$HTTP_BIND_IP" =~ ^[0-9]{1,3}(\.[0-9]{1,3}){3}$ ]] \
    || die "--bind must be an IPv4 address"
  [[ -n "$RSCTF_IMAGE" ]] \
    || die "--image is required when running outside a verified release bundle; use an immutable repository@sha256:digest reference"
  [[ "$RSCTF_IMAGE" =~ ^[A-Za-z0-9._/@:-]+$ ]] || die "image contains unsupported characters"
  if [[ ! "$RSCTF_IMAGE" =~ @sha256:[0-9A-Fa-f]{64}$ ]]; then
    warn "the explicit server image override is mutable; use an image@sha256:digest reference for production"
  fi

  if [[ "$MODE" == "caddy" ]]; then
    [[ "$DOMAIN" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] \
      || die "Caddy mode requires a valid --domain without a scheme or path"
    PUBLIC_URL="https://$DOMAIN"
  elif [[ "$MODE" == "proxy" ]]; then
    if [[ -z "$PUBLIC_URL" && -n "$DOMAIN" ]]; then PUBLIC_URL="https://$DOMAIN"; fi
    valid_public_url "$PUBLIC_URL" || die "proxy mode requires an HTTP(S) origin in --public-url (or --domain)"
  else
    PUBLIC_URL=${PUBLIC_URL:-"http://localhost:$HTTP_PORT"}
  fi

  valid_public_url "$PUBLIC_URL" || die "public URL must be an HTTP(S) origin without a path"
  [[ "$TRUSTED_PROXY_CIDRS" =~ ^[A-Fa-f0-9:.,/]*$ ]] \
    || die "trusted proxy CIDRs contain unsupported characters (do not include spaces)"

  if [[ $AD_VPN -eq 1 ]]; then DOCKER_BACKEND=1; fi
  if [[ $DOCKER_BACKEND -lt 0 ]]; then DOCKER_BACKEND=0; fi
  if [[ $DOCKER_BACKEND -eq 1 ]]; then
    if [[ -z "$PUBLIC_ENTRY" ]]; then
      PUBLIC_ENTRY=${DOMAIN:-}
      if [[ -z "$PUBLIC_ENTRY" ]]; then
        PUBLIC_ENTRY=${PUBLIC_URL#*://}
        PUBLIC_ENTRY=${PUBLIC_ENTRY%%/*}
        PUBLIC_ENTRY=${PUBLIC_ENTRY%%:*}
      fi
    fi
    PUBLIC_ENTRY=${PUBLIC_ENTRY:-localhost}
    [[ "$PUBLIC_ENTRY" =~ ^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$ ]] \
      || die "public entry must be a DNS name or IPv4 address without a scheme or port"
  fi

  if [[ $AD_VPN -eq 1 && "$PUBLIC_ENTRY" == "localhost" ]]; then
    die "A&D VPN needs a player-reachable --public-entry"
  fi
}

compose_file_value() {
  local compose_files="compose.yml"
  if [[ "$MODE" == "caddy" ]]; then compose_files+=":compose.caddy.yml"; fi
  if [[ $AD_VPN -eq 1 ]]; then
    compose_files+=":compose.ad-vpn.yml"
    if [[ "$MODE" == "caddy" ]]; then
      compose_files+=":compose.event-vpn-ingress.yml"
    fi
  elif [[ $DOCKER_BACKEND -eq 1 ]]; then
    compose_files+=":compose.docker.yml"
  fi
  printf '%s\n' "$compose_files"
}

cookie_secure_value() {
  if [[ "$PUBLIC_URL" == https://* ]]; then printf 'true\n'; else printf 'false\n'; fi
}

write_new_environment() {
  local postgres_password jwt_secret files proxy_subnet
  postgres_password=$(random_hex 24)
  jwt_secret=$(random_hex 32)
  files=$(compose_file_value)
  proxy_subnet="172.31.252.0/24"
  if [[ "$MODE" == "caddy" && -z "$TRUSTED_PROXY_CIDRS" ]]; then
    TRUSTED_PROXY_CIDRS="172.31.252.2/32"
  fi

  umask 077
  {
    printf 'COMPOSE_PROJECT_NAME=rsctf\n'
    printf 'COMPOSE_FILE=%s\n' "$files"
    printf 'RSCTF_IMAGE=%s\n' "$RSCTF_IMAGE"
    printf '\nPOSTGRES_USER=rsctf\nPOSTGRES_DB=rsctf\n'
    printf 'POSTGRES_PASSWORD=%s\n' "$postgres_password"
    printf 'RSCTF_JWT_SECRET=%s\n' "$jwt_secret"
    printf 'RSCTF_IDENTITY_HASH_KEY=%s\n' "$(random_hex 32)"
    printf 'RSCTF_EVENT_VPN_CREDENTIAL_KEY=%s\n' "$(random_hex 32)"
    printf 'RSCTF_BOOTSTRAP_AUTO=true\nRSCTF_BOOTSTRAP_TOKEN=\n'
    printf 'RSCTF_DOCKER_SCOPE=%s\n' "$(random_hex 16)"
    printf '\nRSCTF_PUBLIC_URL=%s\n' "$PUBLIC_URL"
    printf 'RSCTF_NETWORK_IPS=\n'
    printf 'RSCTF_COOKIE_SECURE=%s\n' "$(cookie_secure_value)"
    printf 'RSCTF_USE_CAPTCHA=false\n'
    printf 'RSCTF_ALLOW_COMPETITION_HISTORY_PURGE=false\n'
    printf 'RSCTF_HTTP_BIND_IP=%s\n' "$HTTP_BIND_IP"
    printf 'RSCTF_HTTP_PORT=%s\n' "$HTTP_PORT"
    printf 'RSCTF_TRUSTED_PROXY_CIDRS=%s\n' "$TRUSTED_PROXY_CIDRS"
    printf '\nRUST_LOG=info\nREDIS_MAXMEMORY=256mb\n'
    printf 'RSCTF_DB_MAX_CONNECTIONS=50\nRSCTF_PROVISIONING_CONCURRENCY=4\n'
    printf 'RSCTF_CONTAINER_MAX_MEMORY_MB=4096\nRSCTF_CONTAINER_MAX_CPU_COUNT=8\n'
    printf '\nRSCTF_DOCKER_PUBLIC_ENTRY=%s\n' "${PUBLIC_ENTRY:-localhost}"
    printf 'RSCTF_CHALLENGE_PROXY_SUBNET=172.31.253.0/24\n'
    printf 'RSCTF_DOCKER_PROXY_BIND=172.31.253.1\n'
    printf 'RSCTF_CHALLENGE_PROXY_BRIDGE=rsctf-proxy0\n'
    printf 'RSCTF_DOMAIN=%s\n' "${DOMAIN:-localhost}"
    printf 'RSCTF_PROXY_SUBNET=%s\n' "$proxy_subnet"
    printf 'RSCTF_CADDY_IP=172.31.252.2\n'
    printf '\nRSCTF_AD_VPN_SERVICES_NETWORK=rsctf-ad\n'
    printf 'RSCTF_AD_VPN_CLIENT_CIDR=10.13.0.0/19\n'
    printf 'RSCTF_AD_VPN_SERVICES_CIDR=10.13.40.0/24\n'
    printf 'RSCTF_EVENT_VPN_HUB_ADDRESS=10.13.0.1\n'
    printf 'RSCTF_EVENT_VPN_BACKEND_IP=10.13.40.2\n'
    printf 'RSCTF_EVENT_VPN_INGRESS_IP=10.13.40.253\n'
    printf 'RSCTF_AD_VPN_SERVER_ENDPOINT=%s:51820\n' "${PUBLIC_ENTRY:-localhost}"
    printf 'RSCTF_AD_VPN_PORT=51820\nRSCTF_AD_SSH_PORT=2222\n'
  } >"$ENV_FILE"
  chmod 600 "$ENV_FILE"
  info "Created $ENV_FILE with new random database and JWT secrets"
}

append_env_if_missing() {
  local key=$1 value=$2
  if ! env_has "$key"; then
    printf '%s=%s\n' "$key" "$value" >>"$ENV_FILE"
  fi
}

migrate_legacy_env_default() {
  local key=$1 old_value=$2 new_value=$3 assignment_count temporary
  assignment_count=$(grep -c "^${key}=" "$ENV_FILE" || true)
  [[ "$assignment_count" -le 1 ]] \
    || die "$ENV_FILE contains duplicate $key assignments; keep one value before upgrading"
  [[ "$assignment_count" -eq 1 ]] || return 0
  [[ "$(env_get "$key")" == "$old_value" ]] || return 0
  temporary=$(mktemp "${ENV_FILE}.migration.XXXXXX")
  if ! awk -v before="${key}=${old_value}" -v after="${key}=${new_value}" \
    '{ if ($0 == before) print after; else print }' "$ENV_FILE" >"$temporary"; then
    rm -f -- "$temporary"
    die "could not migrate the legacy $key default"
  fi
  chmod 600 "$temporary"
  mv -- "$temporary" "$ENV_FILE"
  info "Raised legacy default $key from $old_value to $new_value for the maintained pool budget"
}

complete_existing_environment() {
  local compose_project_name
  warn "Keeping existing secrets and custom values in $ENV_FILE; recognized legacy safety defaults may be raised"
  umask 077
  migrate_legacy_env_default RSCTF_DB_MAX_CONNECTIONS 33 34
  migrate_legacy_env_default RSCTF_DB_MAX_CONNECTIONS 34 50
  migrate_legacy_env_default RSCTF_CONTROL_DB_MAX_CONNECTIONS 21 22
  migrate_legacy_env_default RSCTF_CONTROL_DB_MAX_CONNECTIONS 22 38
  migrate_legacy_env_default RSCTF_WEB_DB_MAX_CONNECTIONS 26 27
  append_env_if_missing COMPOSE_PROJECT_NAME rsctf
  compose_project_name="$(env_get COMPOSE_PROJECT_NAME)"
  compose_project_name="${compose_project_name:-rsctf}"
  append_env_if_missing COMPOSE_FILE "$(compose_file_value)"
  append_env_if_missing RSCTF_IMAGE "$RSCTF_IMAGE"
  append_env_if_missing POSTGRES_USER rsctf
  append_env_if_missing POSTGRES_DB rsctf
  append_env_if_missing POSTGRES_PASSWORD "$(random_hex 24)"
  append_env_if_missing RSCTF_JWT_SECRET "$(random_hex 32)"
  append_env_if_missing RSCTF_IDENTITY_HASH_KEY "$(random_hex 32)"
  append_env_if_missing RSCTF_EVENT_VPN_CREDENTIAL_KEY "$(random_hex 32)"
  append_env_if_missing RSCTF_BOOTSTRAP_AUTO true
  append_env_if_missing RSCTF_BOOTSTRAP_TOKEN ""
  append_env_if_missing RSCTF_DOCKER_SCOPE "$(random_hex 16)"
  append_env_if_missing RSCTF_PUBLIC_URL "$PUBLIC_URL"
  append_env_if_missing RSCTF_NETWORK_IPS ""
  append_env_if_missing RSCTF_COOKIE_SECURE "$(cookie_secure_value)"
  append_env_if_missing RSCTF_USE_CAPTCHA false
  append_env_if_missing RSCTF_HTTP_BIND_IP "$HTTP_BIND_IP"
  append_env_if_missing RSCTF_HTTP_PORT "$HTTP_PORT"
  if [[ "$(env_get COMPOSE_FILE)" == *compose.caddy.yml* && -z "$TRUSTED_PROXY_CIDRS" ]]; then
    TRUSTED_PROXY_CIDRS=172.31.252.2/32
  fi
  append_env_if_missing RSCTF_TRUSTED_PROXY_CIDRS "$TRUSTED_PROXY_CIDRS"
  append_env_if_missing RUST_LOG info
  append_env_if_missing REDIS_MAXMEMORY 256mb
  append_env_if_missing RSCTF_DB_MAX_CONNECTIONS 50
  append_env_if_missing RSCTF_PROVISIONING_CONCURRENCY 4
  append_env_if_missing RSCTF_CONTAINER_MAX_MEMORY_MB 4096
  append_env_if_missing RSCTF_CONTAINER_MAX_CPU_COUNT 8
  append_env_if_missing RSCTF_DOCKER_PUBLIC_ENTRY "${PUBLIC_ENTRY:-localhost}"
  append_env_if_missing RSCTF_CHALLENGE_PROXY_SUBNET 172.31.253.0/24
  append_env_if_missing RSCTF_DOCKER_PROXY_BIND 172.31.253.1
  append_env_if_missing RSCTF_CHALLENGE_PROXY_BRIDGE rsctf-proxy0
  append_env_if_missing RSCTF_DOMAIN "${DOMAIN:-localhost}"
  append_env_if_missing RSCTF_PROXY_SUBNET 172.31.252.0/24
  append_env_if_missing RSCTF_CADDY_IP 172.31.252.2
  append_env_if_missing RSCTF_AD_VPN_SERVICES_NETWORK "${compose_project_name}-ad"
  append_env_if_missing RSCTF_AD_VPN_CLIENT_CIDR 10.13.0.0/19
  append_env_if_missing RSCTF_AD_VPN_SERVICES_CIDR 10.13.40.0/24
  append_env_if_missing RSCTF_EVENT_VPN_HUB_ADDRESS 10.13.0.1
  append_env_if_missing RSCTF_EVENT_VPN_BACKEND_IP 10.13.40.2
  append_env_if_missing RSCTF_EVENT_VPN_INGRESS_IP 10.13.40.253
  append_env_if_missing RSCTF_AD_VPN_SERVER_ENDPOINT "${PUBLIC_ENTRY:-localhost}:51820"
  append_env_if_missing RSCTF_AD_VPN_PORT 51820
  append_env_if_missing RSCTF_AD_SSH_PORT 2222
  chmod 600 "$ENV_FILE"
}

guard_missing_environment_with_existing_data() {
  [[ -f "$ENV_FILE" ]] && return 0
  command -v docker >/dev/null 2>&1 || return 0
  docker info >/dev/null 2>&1 || return 0

  local volume
  while IFS= read -r volume; do
    [[ -z "$volume" ]] && continue
    die "found existing rsctf data volume '$volume' but $ENV_FILE is missing. Restore the original .env (especially POSTGRES_PASSWORD, RSCTF_JWT_SECRET, and RSCTF_IDENTITY_HASH_KEY) before continuing"
  done < <(
    docker volume ls --quiet \
      --filter label=com.docker.compose.project=rsctf \
      --filter label=com.docker.compose.volume=postgres_data
  )
}

check_environment_values() {
  local jwt identity_hash_key bootstrap_token password public_url files
  local proxy_bind proxy_subnet proxy_bridge vpn_credential_key
  jwt=$(env_get RSCTF_JWT_SECRET)
  identity_hash_key=$(env_get RSCTF_IDENTITY_HASH_KEY)
  bootstrap_token=$(env_get RSCTF_BOOTSTRAP_TOKEN)
  password=$(env_get POSTGRES_PASSWORD)
  public_url=$(env_get RSCTF_PUBLIC_URL)
  files=$(env_get COMPOSE_FILE)

  [[ ${#jwt} -ge 32 ]] || die "RSCTF_JWT_SECRET in deploy/.env must be at least 32 characters"
  [[ "$jwt" != "change-me-in-production" && "$jwt" != "insecure-dev-secret-change-me" ]] \
    || die "replace the insecure RSCTF_JWT_SECRET in deploy/.env"
  [[ ${#identity_hash_key} -ge 32 ]] \
    || die "RSCTF_IDENTITY_HASH_KEY in deploy/.env must be at least 32 characters"
  [[ "$identity_hash_key" != "$jwt" && "$identity_hash_key" != "change-me-in-production" ]] \
    || die "RSCTF_IDENTITY_HASH_KEY must be a dedicated random secret, distinct from RSCTF_JWT_SECRET"
  if [[ -n "$bootstrap_token" || "$(env_get RSCTF_BOOTSTRAP_AUTO)" == false || "$(env_get RSCTF_BOOTSTRAP_AUTO)" == 0 ]]; then
    [[ ${#bootstrap_token} -ge 32 ]] \
      || die "Manual setup needs RSCTF_BOOTSTRAP_TOKEN with at least 32 characters; otherwise use RSCTF_BOOTSTRAP_AUTO=true."
  fi
  [[ "$password" =~ ^[A-Za-z0-9._~-]+$ ]] \
    || die "POSTGRES_PASSWORD must be non-empty and URL-safe (letters, numbers, . _ ~ -)"
  valid_public_url "$public_url" \
    || die "RSCTF_PUBLIC_URL in deploy/.env must be an HTTP(S) origin without a path"
  [[ -n "$files" ]] || die "COMPOSE_FILE is missing from deploy/.env"

  if [[ "$files" == *compose.caddy.yml* ]]; then
    [[ -n "$(env_get RSCTF_DOMAIN)" ]] || die "RSCTF_DOMAIN is required by the Caddy override"
    [[ -n "$(env_get RSCTF_TRUSTED_PROXY_CIDRS)" ]] \
      || die "Caddy requires RSCTF_TRUSTED_PROXY_CIDRS (normally the RSCTF_PROXY_SUBNET)"
  fi
  if [[ "$files" == *compose.docker.yml* || "$files" == *compose.ad-vpn.yml* ]]; then
    [[ -n "$(env_get RSCTF_DOCKER_PUBLIC_ENTRY)" ]] \
      || die "the Docker backend requires RSCTF_DOCKER_PUBLIC_ENTRY"
    proxy_bind=$(env_get RSCTF_DOCKER_PROXY_BIND)
    proxy_subnet=$(env_get RSCTF_CHALLENGE_PROXY_SUBNET)
    proxy_bridge=$(env_get RSCTF_CHALLENGE_PROXY_BRIDGE)
    [[ "$proxy_bind" =~ ^[0-9]{1,3}(\.[0-9]{1,3}){3}$ && "$proxy_bind" != "0.0.0.0" ]] \
      || die "the Docker backend requires a private IPv4 RSCTF_DOCKER_PROXY_BIND"
    [[ "$proxy_subnet" =~ ^[0-9]{1,3}(\.[0-9]{1,3}){3}/[0-9]{1,2}$ ]] \
      || die "the Docker backend requires an IPv4 RSCTF_CHALLENGE_PROXY_SUBNET"
    [[ "$proxy_bridge" =~ ^[A-Za-z0-9_.-]+$ && ${#proxy_bridge} -le 15 ]] \
      || die "RSCTF_CHALLENGE_PROXY_BRIDGE must be a Linux interface name of at most 15 characters"
  fi
  if [[ "$files" == *compose.ad-vpn.yml* ]]; then
    vpn_credential_key=$(env_get RSCTF_EVENT_VPN_CREDENTIAL_KEY)
    [[ ${#vpn_credential_key} -ge 32 && ! "$vpn_credential_key" =~ [[:space:]] ]] \
      || die "A&D/KotH player VPN requires a persistent RSCTF_EVENT_VPN_CREDENTIAL_KEY with at least 32 non-whitespace characters"
    [[ "$vpn_credential_key" != "$jwt" && "$vpn_credential_key" != "$identity_hash_key" ]] \
      || die "RSCTF_EVENT_VPN_CREDENTIAL_KEY must be independent from the JWT and identity keys"
    [[ -n "$(env_get RSCTF_AD_VPN_SERVER_ENDPOINT)" ]] \
      || die "the A&D VPN requires RSCTF_AD_VPN_SERVER_ENDPOINT"
  fi
  if [[ "$files" == *compose.event-vpn-ingress.yml* ]]; then
    [[ "$files" == *compose.caddy.yml* && "$files" == *compose.ad-vpn.yml* ]] \
      || die "the event VPN ingress requires both the Caddy and A&D VPN overrides"
  fi
}

validate_compose() {
  check_environment_values
  info "Validating the Docker Compose configuration"
  compose config --quiet
}

preflight() {
  if [[ $CONFIGURE_ONLY -eq 0 ]]; then
    local disk_used
    disk_used=$(df -P "$DEPLOY_DIR" 2>/dev/null | awk 'NR == 2 { gsub(/%/, "", $5); print $5 }')
    if [[ "$disk_used" =~ ^[0-9]+$ ]]; then
      ((disk_used < 90)) \
        || die "the deployment filesystem is ${disk_used}% full; free Docker/host space before pulling or starting rsctf"
      if ((disk_used >= 80)); then
        warn "the deployment filesystem is ${disk_used}% full; free space and verify log rotation before an event"
      fi
    else
      warn "could not determine deployment filesystem usage"
    fi
  fi

  local files
  if [[ -f "$ENV_FILE" ]]; then files=$(env_get COMPOSE_FILE); else files=$(compose_file_value); fi
  # Configuration can be prepared on a different host from the one that will run it.
  [[ $CONFIGURE_ONLY -eq 0 ]] || return 0
  if [[ "$files" == *compose.docker.yml* || "$files" == *compose.ad-vpn.yml* ]]; then
    [[ "$(uname -s)" == Linux ]] \
      || die "the Docker challenge backend requires Linux host-firewall isolation"
    [[ -S /var/run/docker.sock ]] || die "the Docker backend needs /var/run/docker.sock"
  fi
  if [[ "$files" == *compose.ad-vpn.yml* ]]; then
    [[ "$(uname -s)" == Linux ]] || die "the A&D WireGuard mode requires a Linux host"
    [[ -c /dev/net/tun ]] || die "the A&D VPN needs /dev/net/tun on the host"
    if [[ ! -d /sys/module/wireguard ]]; then
      warn "the WireGuard kernel module is not visible; load it with 'sudo modprobe wireguard' if startup fails"
    fi
  fi
}

doctor() {
  local failures=0
  printf '%srsctf deployment doctor%s\n' "$BOLD" "$RESET"
  if command -v docker >/dev/null 2>&1; then
    printf '  %sok%s  Docker CLI\n' "$GREEN" "$RESET"
  else
    printf '  %sfail%s Docker CLI not found\n' "$RED" "$RESET"; failures=$((failures + 1))
  fi
  if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
    printf '  %sok%s  Docker Compose v2\n' "$GREEN" "$RESET"
  else
    printf '  %sfail%s Docker Compose v2 unavailable\n' "$RED" "$RESET"; failures=$((failures + 1))
  fi
  if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
    printf '  %sok%s  Docker daemon access\n' "$GREEN" "$RESET"
  else
    printf '  %sfail%s Docker daemon unavailable or permission denied\n' "$RED" "$RESET"; failures=$((failures + 1))
  fi
  local disk_used
  disk_used=$(df -P "$DEPLOY_DIR" 2>/dev/null | awk 'NR == 2 { gsub(/%/, "", $5); print $5 }')
  if [[ "$disk_used" =~ ^[0-9]+$ ]] && ((disk_used < 80)); then
    printf '  %sok%s  deployment filesystem %s%% used\n' "$GREEN" "$RESET" "$disk_used"
  elif [[ "$disk_used" =~ ^[0-9]+$ ]] && ((disk_used < 90)); then
    printf '  %swarn%s deployment filesystem %s%% used; free space before an event\n' \
      "$YELLOW" "$RESET" "$disk_used"
  elif [[ "$disk_used" =~ ^[0-9]+$ ]]; then
    printf '  %sfail%s deployment filesystem %s%% used\n' "$RED" "$RESET" "$disk_used"
    failures=$((failures + 1))
  else
    printf '  %swarn%s deployment filesystem usage unavailable\n' "$YELLOW" "$RESET"
  fi
  if [[ -f "$ENV_FILE" ]]; then
    printf '  %sok%s  deploy/.env exists\n' "$GREEN" "$RESET"
    if (check_environment_values) >/dev/null 2>&1; then
      printf '  %sok%s  required settings and secrets\n' "$GREEN" "$RESET"
    else
      printf '  %sfail%s invalid deploy/.env values\n' "$RED" "$RESET"; failures=$((failures + 1))
    fi
    if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1 \
      && compose config --quiet >/dev/null 2>&1; then
      printf '  %sok%s  Compose configuration renders\n' "$GREEN" "$RESET"
    else
      printf '  %sfail%s Compose configuration does not render\n' "$RED" "$RESET"; failures=$((failures + 1))
    fi
    local files
    files=$(env_get COMPOSE_FILE)
    if [[ "$files" == *compose.docker.yml* || "$files" == *compose.ad-vpn.yml* ]]; then
      if [[ -S /var/run/docker.sock ]]; then
        printf '  %sok%s  Docker socket present\n' "$GREEN" "$RESET"
      else
        printf '  %sfail%s Docker socket missing\n' "$RED" "$RESET"; failures=$((failures + 1))
      fi
    fi
    if [[ "$files" == *compose.ad-vpn.yml* ]]; then
      if [[ -c /dev/net/tun ]]; then
        printf '  %sok%s  /dev/net/tun present\n' "$GREEN" "$RESET"
      else
        printf '  %sfail%s /dev/net/tun missing\n' "$RED" "$RESET"; failures=$((failures + 1))
      fi
    fi
  else
    printf '  %swarn%s deploy/.env has not been created; run the installer\n' "$YELLOW" "$RESET"
  fi
  ((failures == 0)) || return 1
}

pull_images() {
  local service
  info "Pulling dependency images"
  while IFS= read -r service; do
    [[ "$service" == rsctf ]] && continue
    compose pull "$service"
  done < <(compose config --services)

  local configured_image
  configured_image=$(env_get RSCTF_IMAGE)
  info "Pulling ${configured_image}"
  compose pull rsctf || die "could not pull the rsctf image. Check --image/RSCTF_IMAGE, registry access, and network connectivity; end-user installs require a published image"
}

wait_for_health() {
  local deadline=$((SECONDS + HEALTH_TIMEOUT))
  info "Waiting up to ${HEALTH_TIMEOUT}s for rsctf /healthz"
  while ((SECONDS < deadline)); do
    if compose exec -T rsctf python3 -c \
      "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8080/healthz', timeout=3).read()" \
      >/dev/null 2>&1; then
      return 0
    fi
    sleep 3
  done
  warn "rsctf did not become healthy in time; recent logs follow"
  compose logs --tail 100 rsctf >&2 || true
  return 1
}

print_bootstrap_token_hint() {
  printf 'Open %s/account/register?bootstrap=1 and create your administrator.\n' "$(env_get RSCTF_PUBLIC_URL)"
  printf 'Copy the setup token shown in the first-start Docker logs. View them with:\n'
  printf '  cd %q && docker compose logs rsctf\n' "$DEPLOY_DIR"
}

main() {
  if [[ $DOCTOR_ONLY -eq 1 ]]; then
    doctor
    exit
  fi

  preflight_tools

  if [[ -f "$ENV_FILE" ]]; then
    local existing_image
    existing_image=$(env_get RSCTF_IMAGE)
    if [[ -n "$existing_image" ]]; then
      RSCTF_IMAGE=$existing_image
    fi
    MODE=${MODE:-local}
    validate_inputs
    preflight
    complete_existing_environment
  else
    guard_missing_environment_with_existing_data
    if [[ $NON_INTERACTIVE -eq 0 ]]; then
      prompt_configuration
    else
      MODE=${MODE:-local}
    fi
    validate_inputs
    preflight
    write_new_environment
  fi

  validate_compose
  # Standalone installer extracts may lack the optional Python management CLI.
  if [[ -f "$REPO_ROOT/scripts/rsctf_services.py" ]] && command -v python3 >/dev/null; then
    compose config --services | python3 "$REPO_ROOT/scripts/rsctf_services.py" "$(env_get COMPOSE_PROJECT_NAME)"
  fi
  if [[ $CONFIGURE_ONLY -eq 1 ]]; then
    printf '\n%sConfiguration is ready.%s No containers were started.\n' "$BOLD" "$RESET"
    printf 'Start later with: cd %q && docker compose up -d\n' "$DEPLOY_DIR"
    print_bootstrap_token_hint
    return
  fi

  pull_images
  configure_patch_builder
  info "Starting rsctf"
  compose up -d --remove-orphans --pull never
  wait_for_health

  local url
  url=$(env_get RSCTF_PUBLIC_URL)
  printf '\n%srsctf is ready: %s%s\n' "$BOLD" "$url" "$RESET"
  if ! compose logs --no-color --no-log-prefix --since "$INSTALL_STARTED_AT" --tail 100 rsctf \
    | awk '/^RSCTF FIRST-TIME SETUP$/ {show=1} show {print} /^This token stops/ {show=0}'; then
    warn "Could not read startup instructions; use docker compose logs rsctf."
  fi
  print_bootstrap_token_hint
  printf 'Manage it with: cd %q && docker compose ps\n' "$DEPLOY_DIR"
}

main
}
