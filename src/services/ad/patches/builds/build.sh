#!/bin/sh
set -eu
umask 077
mkdir -p /work/home /work/tmp /work/run /work/source /work/base /work/recipe
tar -xf /work/input/source.tar -C /work/source
tar -xf /work/input/base.tar -C /work/base
cp /work/input/Dockerfile /work/recipe/Dockerfile
base=$(cat /work/input/base-digest)
rm -rf /work/input
buildkitd --root /work/state --addr unix:///work/run/buildkit.sock \
  --oci-worker=true --containerd-worker=false --oci-worker-snapshotter=native \
  --oci-worker-net=host >/dev/null 2>&1 &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || true' EXIT
ctl() { buildctl --addr unix:///work/run/buildkit.sock "$@"; }
until ctl debug workers >/dev/null 2>&1; do
  kill -0 "$daemon"
  sleep 1
done
# BusyBox ash counts 512-byte blocks: 524288 blocks = 256 MiB.
ulimit -f 524288
printf 'RSCTF_PATCH_BUILDING\n'
ctl build --frontend dockerfile.v0 --local context=/work/source --local dockerfile=/work/recipe \
  --opt force-network-mode=none --opt no-cache= --oci-layout patchbase=/work/base \
  --opt "context:rsctf-starter=oci-layout://patchbase@$base" \
  --output type=oci,dest=/work/result.oci,compression=uncompressed,force-compression=true >/dev/null 2>&1
test "$(wc -c < /work/result.oci)" -le 268435456
printf 'RSCTF_PATCH_READY\n'
# Keep the private tmpfs alive while the coordinator retrieves the bounded archive.
sleep 300
