#!/bin/sh
set -eu
umask 077
mkdir -p /work/home /work/tmp /work/run /work/source /work/base /work/recipe
tar -xf /work/input/source.tar -C /work/source || { echo RSCTF_PATCH_STORAGE_LIMIT; exit 1; }
tar -xf /work/input/base.tar -C /work/base || { echo RSCTF_PATCH_STORAGE_LIMIT; exit 1; }
cp /work/input/Dockerfile /work/recipe/Dockerfile
base=$(cat /work/input/base-digest)
rm -rf /work/input
buildkitd --root /work/state --addr unix:///work/run/buildkit.sock \
  --oci-worker=true --containerd-worker=false --oci-worker-snapshotter=overlayfs \
  --oci-worker-net=host >/dev/null 2>&1 &
daemon=$!
trap 'kill "$daemon" 2>/dev/null || true' EXIT
ctl() { buildctl --addr unix:///work/run/buildkit.sock "$@"; }
until ctl debug workers >/dev/null 2>&1; do
  kill -0 "$daemon"
  sleep 1
done
# The coordinator supplies the same bounded output budget used by the verifier.
# BusyBox ash counts 512-byte blocks. Only the exporter inherits this ceiling.
ulimit -f "$((RSCTF_OUTPUT_BYTES / 512))"
printf 'RSCTF_PATCH_BUILDING\n'
(
if ctl build --frontend dockerfile.v0 --local context=/work/source --local dockerfile=/work/recipe \
  --opt force-network-mode=none --opt no-cache= --oci-layout patchbase=/work/base \
  --opt "context:rsctf-starter=oci-layout://patchbase@$base" \
  --output type=oci,dest=/work/result.oci,compression=uncompressed,force-compression=true 2>&1; then
  echo 0 > /tmp/rsctf-build.status
else
  echo 1 > /tmp/rsctf-build.status
fi
) | tail -c 65536 > /tmp/rsctf-build.log
# Keep these small diagnostics outside /work so a full build volume still
# reports the fixed storage error. Their contents never reach player output.
if [ "$(cat /tmp/rsctf-build.status)" != 0 ]; then
  if grep -qi 'no space left on device\|disk quota exceeded' /tmp/rsctf-build.log; then
    echo RSCTF_PATCH_STORAGE_LIMIT
  elif [ -f /work/result.oci ] && [ "$(wc -c < /work/result.oci)" -ge "$RSCTF_OUTPUT_BYTES" ]; then
    echo RSCTF_PATCH_OUTPUT_LIMIT
  fi
  exit 1
fi
[ "$(wc -c < /work/result.oci)" -le "$RSCTF_OUTPUT_BYTES" ] || { echo RSCTF_PATCH_OUTPUT_LIMIT; exit 1; }
rm -f /tmp/rsctf-build.log /tmp/rsctf-build.status
printf 'RSCTF_PATCH_READY\n'
# Keep the private tmpfs alive while the coordinator retrieves the bounded archive.
sleep 300
