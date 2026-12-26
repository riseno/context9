#!/usr/bin/env bash
# Times the Laravel Cloud build of the current HEAD, as Cloud runs it: `npm ci --audit false`,
# `npm run build`, `cargo build --release`, as a non-root user with no apt-get, against Cloud's
# 15-minute limit (docs/ops/BUILD.md).
#
#   scripts/cloud-build-time.sh cold [--cpus N] [--dry-run]   everything from scratch
#   scripts/cloud-build-time.sh warm [--cpus N] [--dry-run]   the target and cargo caches of the last
#                                                             `cold`, after touching src/main.rs
#   scripts/cloud-build-time.sh clean                         removes the caches and the clones
#
# One measuring container at a time, `--memory 6g`, 4 CPUs unless told. Cloud's builder size is not
# documented, so run it at --cpus 4 and --cpus 2. Raw logs: $SCRATCH/context9-m5-buildtime/.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
scratch=${SCRATCH:-${TMPDIR:-/tmp}}/context9-m5-buildtime
image=context9:m5-cloudbuild
container=context9-m5-buildtime
volumes=(context9-m5-bt-cargo context9-m5-bt-target)

mode=${1:-}
shift || true
cpus=4
dry=0
while [[ $# -gt 0 ]]; do
    case $1 in
        --cpus) cpus=$2; shift 2 ;;
        --dry-run) dry=1; shift ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

run() { if [[ $dry == 1 ]]; then echo "+ $*"; else "$@"; fi; }

case $mode in
    clean)
        docker rm -f "$container" >/dev/null 2>&1 || true
        docker volume rm "${volumes[@]}" >/dev/null 2>&1 || true
        rm -rf "${scratch:?}"/src-*
        exit 0 ;;
    cold | warm) ;;
    *) echo "usage: $0 cold|warm|clean [--cpus N] [--dry-run]" >&2; exit 2 ;;
esac

stamp=$(date +%Y%m%d-%H%M%S)
log=$scratch/$mode-${cpus}cpu-$stamp.log
src=$scratch/src-$mode-$cpus
mkdir -p "$scratch"

echo "plan: $mode build of $(git -C "$root" rev-parse --short HEAD) at $cpus CPUs, 6g, image $image"
run docker image inspect "$image" >/dev/null 2>&1 || run docker buildx build --builder context9-m5-builder --load \
    --platform linux/arm64 -t "$image" -f "$root/deploy/cloud-build.Dockerfile" "$root/deploy"
if [[ $mode == cold ]]; then
    run docker volume rm "${volumes[@]}" >/dev/null 2>&1 || true
fi
run rm -rf "$src"
run git clone --quiet --no-hardlinks "$root" "$src"
[[ $dry == 1 ]] && { echo "+ docker run (npm ci, npm run build, cargo build --release) | tee $log"; exit 0; }

# The steps run in the container's own filesystem (the clone is copied in), not on the bind mount,
# which is slow for node_modules; the cargo home and the target directory are the cached volumes.
steps='set -eu
cp -R /src/. /workspace/
if [ "$MODE" = warm ]; then touch src/main.rs; fi
step() { name=$1; shift; start=$(date +%s.%N); "$@"; end=$(date +%s.%N); awk -v n="$name" -v a="$start" -v b="$end" "BEGIN { printf \"STEP %s %.1f\\n\", n, b - a }"; }
step npm-ci npm ci --audit false
step npm-build npm run build
step cargo-build cargo build --release
./target/release/context9-server list >/dev/null && echo "BINARY runs"'

docker rm -f "$container" >/dev/null 2>&1 || true
docker run -d --name "$container" --platform linux/arm64 --cpus "$cpus" --memory 6g -e MODE="$mode" \
    -e CARGO_TARGET_DIR=/workspace/target \
    -v "${volumes[0]}:/cargo-home" -v "${volumes[1]}:/workspace/target" \
    -v "$src:/src:ro" "$image" bash -c "$steps" >/dev/null

peak=0
while [[ $(docker inspect -f '{{.State.Running}}' "$container") == true ]]; do
    used=$(docker stats --no-stream --format '{{.MemUsage}}' "$container" 2>/dev/null | awk '{print $1}')
    mib=$(awk -v u="$used" 'BEGIN { n = u + 0; if (u ~ /GiB/) n *= 1024; else if (u ~ /KiB/) n /= 1024; print int(n) }')
    [[ ${mib:-0} -gt $peak ]] && peak=$mib
    sleep 5
done
docker logs "$container" >"$log" 2>&1
code=$(docker inspect -f '{{.State.ExitCode}}' "$container")
docker rm "$container" >/dev/null
grep -E '^(STEP|BINARY)' "$log" || true
echo "peak memory ${peak} MiB; exit code $code; log $log"
total=$(awk '/^STEP/ { s += $3 } END { printf "%.1f", s }' "$log")
echo "TOTAL $total s = $(awk -v t="$total" 'BEGIN { printf "%.1f", t / 60 }') min ($mode, $cpus CPUs)"
exit "$code"
