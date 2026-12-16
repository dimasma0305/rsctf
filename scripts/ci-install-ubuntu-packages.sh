#!/usr/bin/env bash
# CI prerequisites come from Ubuntu. Unrelated vendor feeds on hosted runners
# must not determine whether we can install them.
set -euo pipefail

sources=/etc/apt/sources.list.d/ubuntu.sources
if [[ ! -s "$sources" ]]; then
  sources=/etc/apt/sources.list
  grep -Eq '^[[:space:]]*deb[[:space:]]' "$sources" || {
    echo "No Ubuntu APT sources found on this runner" >&2
    exit 1
  }
fi
apt_options=(
  -o "Dir::Etc::sourcelist=$sources"
  -o Dir::Etc::sourceparts=/dev/null
  -o Acquire::Retries=3
)
sudo apt-get "${apt_options[@]}" update --error-on=any
sudo apt-get "${apt_options[@]}" install --yes --no-install-recommends "$@"
