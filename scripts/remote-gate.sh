#!/usr/bin/env bash
# remote-gate.sh — the debug half of the deploy gate, on a Linux runner.
#
# Usage: ./scripts/remote-gate.sh <commit>
#   GATE_HOST (default: runner pick)          override the selected Docker runner
#   GATE_JOBS (default unset: all cores)      compile jobs and test threads
#   GATE_LOCK_WAIT (default 1800)            seconds to wait for the runner lock
#   GATE_NICE (default 0)                     nice level on the runner
#   GATE_DIR  (default ~/work/mailrs-gate)     checkout on that host; its
#                                             target/ is temporary for each run
#   GATE_TARGET_CEILING_GB (default/max 28)   GiB available to build artifacts
#   GATE_TEST_SPG=1                          include experimental embedded SQL tests
#   GATE_WRAP                                 optional wrapper inside bench-lock
#   REMOTE_SYNC                               path to the remote-sync tool
#
# The default gate needs Linux x86_64 with Docker for its container tests.
#
# Clippy, documentation and the whole default workspace test suite. It runs on
# Linux because two of its costs exist only on a Mac: every freshly linked
# test binary is checked by Gatekeeper on its first exec (117 s across 231
# binaries in one measured run), and container tests go through a VM
# (221 s there, 87 s on the Linux runner). The release perf budgets run on
# the benchmark machine they were measured on; see remote-perf-gates.sh.
#
# Materialize the selected commit into a temporary checkout for remote-sync.
# The runner copies that snapshot into its stable build path so tests compiled
# with CARGO_MANIFEST_DIR continue to find fixtures across releases.
set -euo pipefail

SHA="${1:?usage: remote-gate.sh <commit>}"
cd "$(dirname "$0")/.."
HOST=${GATE_HOST:-$(devops runner pick --kind test --platform linux-x86_64 --repo mailrs)}
DIR=${GATE_DIR:-}
lock_wait=${GATE_LOCK_WAIT:-1800}
if [[ ! $lock_wait =~ ^[1-9][0-9]*$ ]]; then
    echo "GATE_LOCK_WAIT must be a positive number of seconds" >&2
    exit 2
fi

source scripts/release-repo.sh
echo "    remote gate on ${HOST}:${DIR:-'~/work/mailrs-gate'} at $SHA"
SYNC=${REMOTE_SYNC:-"$HOME/workspace/goliajp/golia-claude-configs/bin/remote-sync"}
scratch=$(mktemp -d)
snapshot="$scratch/source"
stage="mailrs-gate-${scratch##*/}"
synced=0
cleanup() {
    if [[ $synced == 1 ]]; then
        (cd "$snapshot" && "$SYNC" "$HOST" --name "$stage" --forget) >&2 || true
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
git init -q "$snapshot"
release_read_tree archive --format=tar "$SHA" | tar -xf - -C "$snapshot"
# Include even tracked files matched by ignore rules in the archived commit.
(cd "$snapshot" && git add --force -- . && "$SYNC" "$HOST" --name "$stage")
synced=1
read -r remote_user remote_address < "${XDG_CACHE_HOME:-$HOME/.cache}/remote-sync/devices/$HOST"
wrapper=()
if [[ -n ${GATE_WRAP:-} ]]; then read -ra wrapper <<< "$GATE_WRAP"; fi

# Two time limits, because nothing else ends a hung run: on 2026-10-18 a
# test binary spun for two and a half days, and its run outlived the ssh
# session that started it. gate-test-runner bounds each test binary; the
# outer limit also covers compilation. timeout kills its process group, so
# cargo and the tests it started go with it.
remote_args=(/usr/local/bin/bench-lock heavy --key mailrs:gate:release --max-wait "$lock_wait" --until "+90m mailrs release gate")
remote_args+=(${wrapper[@]+"${wrapper[@]}"} timeout --kill-after=30 90m nice -n "${GATE_NICE:-0}")
remote_args+=(unshare --mount --propagation private bash -s -- "$stage" "${GATE_JOBS:-}" "${GATE_TARGET_CEILING_GB:-28}" "${GATE_TEST_SPG:-0}")
printf -v lock_command ' %q' "${remote_args[@]}"
# SSH starts in the remote user's home. Record this checkout as the lock cwd.
printf -v remote_command 'mkdir -p -- %q && cd -- %q && exec%s' \
    "${DIR:-work/mailrs-gate}" "${DIR:-work/mailrs-gate}" "$lock_command"
# Each argument above was shell-quoted before ssh passes it to the remote shell.
# shellcheck disable=SC2029
ssh "$remote_user@$remote_address" "$remote_command" <<'EOF'
set -euo pipefail
build_dir=$PWD
stage=$1
jobs=$2
ceiling=$3
test_spg=$4
if ! mkdir .mailrs-gate-running; then
    echo "A release gate already owns $build_dir" >&2
    exit 1
fi
trap 'rmdir .mailrs-gate-running' EXIT
if [ -n "$(find . -mindepth 1 -maxdepth 1 ! -name .mailrs-gate-running ! -name target -print -quit)" ] &&
   ! grep -Fqx 'name = "mailrs-webapi"' crates/webapi/Cargo.toml; then
    echo "The configured gate directory contains another project" >&2
    exit 1
fi
rsync -rlpD --checksum --delete --exclude /.remote-sync --exclude /.mailrs-gate-running --exclude /target/ "$HOME/work/$stage/" ./
bash scripts/check-management-inventories.sh
source ~/.cargo/env
export PATH="/usr/local/bin:$PATH"
# on a shared runner: at most this many compile jobs and test threads
if [ -n "$jobs" ]; then
    export CARGO_BUILD_JOBS="$jobs" RUST_TEST_THREADS="$jobs"
fi
triple=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
export "CARGO_TARGET_${triple}_RUNNER=$PWD/scripts/gate-test-runner.sh"

# The runner has root and loop devices. Bound the writable Cargo target
# even if a linker or a failing test grows unexpectedly.
[[ $ceiling =~ ^[1-9][0-9]*$ ]] && (( ceiling <= 28 )) || {
    echo "GATE_TARGET_CEILING_GB must be between 1 and 28" >&2
    exit 2
}
# Retire the previous gate's unbounded local artifacts during migration.
if [[ -d target && ! -L target ]] && ! mountpoint -q target; then
    rm -rf -- target/debug target/release target/doc
fi
mkdir -p target
# Serialize admission through loop attachment. Kernel loop devices are visible
# across mount namespaces, including images whose backing path was unlinked.
fs_device=$(findmnt --noheadings --raw --output MAJ:MIN --target .)
exec 9>"/run/lock/mailrs-gate-scratch-${fs_device}.lock"
flock -x 9
space=$(df -B1 --output=size,used,avail .)
read -r total used available <<< "${space##*$'\n'}"
requested=$((ceiling * 1024 * 1024 * 1024))
reserved=0
loops=$(losetup --list --noheadings --output NAME,BACK-MAJ:MIN)
while read -r loop backing; do
    [[ $backing == "$fs_device" ]] || continue
    capacity=$(blockdev --getsize64 "$loop")
    reserved=$((reserved + capacity))
done <<< "$loops"
if (( requested > available || (used + reserved + requested) * 5 >= total * 4 )); then
    echo "Scratch admission refused (bytes): size=$total used=$used available=$available active_loop_limits=$reserved requested=$requested; projected use must be below 80%" >&2
    exit 75
fi
disk=$(mktemp .gate-disk.XXXXXXXX)
trap 'rm -f -- "$disk"; rmdir .mailrs-gate-running' EXIT
truncate -s "${ceiling}G" "$disk"
mkfs.ext4 -q -m 0 "$disk"
mount -o loop "$disk" target
exec 9>&-
rm -- "$disk"
export CARGO_TARGET_DIR="$PWD/target" CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_PROFILE_DEV_STRIP=symbols CARGO_PROFILE_TEST_STRIP=symbols
# The backing inode stays allocated until the private mount namespace exits.
# Record observed high water in bytes for both successful and failed gates.
peak_file=$(mktemp .gate-peak.XXXXXXXX)
sample_peak() {
    local used
    used=$(df -B1 --output=used target | tail -1)
    if (( used > $(cat "$peak_file") )); then echo "$used" > "$peak_file"; fi
}
echo 0 > "$peak_file"
(while true; do sample_peak; sleep 5; done) &
sampler=$!
finish_gate() {
    kill "$sampler" 2>/dev/null || true
    wait "$sampler" 2>/dev/null || true
    sample_peak
    echo "Cargo target sampled peak (bytes): $(cat "$peak_file")"
    rm -f -- "$peak_file"
    rmdir .mailrs-gate-running
}
trap finish_gate EXIT

# testcontainers goes through bollard, which does not pick up the
# credentials the Docker CLI has, so a cold pull fails with
# "401 authentication required" and reads like an auth bug rather
# than a missing image. Warm them first; each is a no-op once cached.
docker pull -q axllent/mailpit:latest >/dev/null
docker pull -q pgvector/pgvector:pg18 >/dev/null

cargo clippy --workspace --all-targets -- -D warnings

# rustdoc, which clippy does not run. Here rather than on the Mac
# because docs.rs builds on Linux, and some modules exist only there.
bash scripts/check-docs.sh

# Embedded SQL is an opt-in lane; the normal release exercises real PostgreSQL.
if [[ $test_spg == 1 ]]; then
    cargo check -p mailrs-server --features spg --all-targets
    cargo test -p mailrs-server --features spg --lib --no-fail-fast -- core_rpc::tests protocols::tests
fi

# The OCR tests read real models; kept in target/, which survives syncs.
sh scripts/fetch-ocr-models.sh

# --no-fail-fast: cargo stops at the first failing test binary, which
# hides every red behind it. Three separate failures were found this
# way on 2026-07-29, each only after the previous one was fixed.
cargo test --workspace --no-fail-fast
EOF
