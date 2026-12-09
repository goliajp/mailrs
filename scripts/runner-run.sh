#!/usr/bin/env bash
# runner-run.sh — run a test command on a build runner, never here.
#
# Tests do not run on the workstation: every session shares it, and a test
# run there slows all of them. This syncs the tree with remote-sync to the
# runner it picks, staying on the one used last while that one is not
# busy so its target/ stays warm, and runs the command in that checkout
# under `bench-lock heavy`. The exit status is the command's.
#
# Usage:
#   ./scripts/runner-run.sh cargo test -p mailrs-fraud --lib payment
#   ./scripts/runner-run.sh sh -c 'cd web && bun install --frozen-lockfile && bun run test -- --run'
#   RUNNER_KIND=gui RUNNER_PLATFORM=macos-arm64 ./scripts/runner-run.sh ./scripts/ios-build.sh
#
# Environment:
#   RUNNER_KIND      test (default), or gui for the simulator and emulator
#                    suites: picks a gui runner and takes no lock around the
#                    whole command, since ios-build.sh and android-build.sh
#                    take the build lock and the gui lock step by step
#   RUNNER_PLATFORM  platform for the pick: linux (default), linux-x86_64,
#                    macos-arm64, any
#   RUNNER_NEEDS     toolchains the runner must have, as `android+jdk21`
#   RUNNER_HOST      this runner, without a pick: for what only one has,
#                    such as the Android emulator image on mini
#   RUNNER_NAME      checkout name on the runner, ~/work/<name> (default:
#                    this tree's directory name)
#   RUNNER_KEY       bench-lock key (default mailrs:test:<package>, from
#                    the first -p, or mailrs:test:<command>)
#   REMOTE_SYNC      remote-sync to use
set -euo pipefail

if [ $# = 0 ]; then
    echo "usage: runner-run.sh <command> [args...]" >&2
    exit 2
fi
cd "$(dirname "$0")/.."

SYNC=${REMOTE_SYNC:-"$HOME/workspace/goliajp/golia-claude-configs/bin/remote-sync"}
NAME=${RUNNER_NAME:-$(basename "$PWD")}
PLATFORM=${RUNNER_PLATFORM:-linux}
KIND=${RUNNER_KIND:-test}
case "$KIND" in
    test | gui) ;;
    *) echo "runner-run: RUNNER_KIND is test or gui" >&2; exit 2 ;;
esac
state_dir="${XDG_CACHE_HOME:-$HOME/.cache}/mailrs-runner-run"
state="$state_dir/$NAME-$KIND-$PLATFORM"

key=${RUNNER_KEY:-}
if [ -z "$key" ]; then
    prev=
    for a in "$@"; do
        if [ "$prev" = -p ]; then key="mailrs:test:$a"; break; fi
        prev=$a
    done
    key=${key:-"mailrs:test:$(basename "$1")"}
fi

if [ -n "${RUNNER_HOST:-}" ]; then
    out=$("$SYNC" "$RUNNER_HOST" --name "$NAME")
    out+=$'\n'"device=$RUNNER_HOST"
else
    pick="kind=$KIND,platform=$PLATFORM"
    if [ -n "${RUNNER_NEEDS:-}" ]; then pick="$pick,needs=$RUNNER_NEEDS"; fi
    if [ -s "$state" ]; then pick="$pick,stay=$(cat "$state")"; fi
    out=$("$SYNC" auto --pick "$pick" --name "$NAME")
fi
device=$(printf '%s\n' "$out" | sed -n 's/^device=//p' | tail -n 1)
if [ -z "$device" ]; then
    echo "runner-run: remote-sync named no device" >&2
    exit 1
fi
mkdir -p "$state_dir"
printf '%s\n' "$device" > "$state"
read -r user address < "${XDG_CACHE_HOME:-$HOME/.cache}/remote-sync/devices/$device"

printf -v command ' %q' "$@"
# a non-login ssh shell lacks cargo's and Homebrew's paths and ANDROID_HOME
remote="[ -f ~/.cargo/env ] && . ~/.cargo/env;"
# shellcheck disable=SC2016 # expanded by the runner's shell
remote+=' export PATH="$HOME/.bun/bin:/opt/homebrew/bin:/usr/local/bin:$PATH";'
# shellcheck disable=SC2016 # expanded by the runner's shell
remote+=' for d in /opt/android-sdk "$HOME/Library/Android/sdk"; do [ -z "${ANDROID_HOME:-}" ] && [ -d "$d" ] && export ANDROID_HOME="$d"; done;'
printf -v dir '%q' "work/$NAME"
printf -v qkey '%q' "$key"
if [ "$KIND" = test ]; then
    remote+=" cd $dir && exec /usr/local/bin/bench-lock heavy --key $qkey --max-wait 1800$command"
else
    remote+=" cd $dir && exec$command"
fi
echo "runner-run: $device:~/work/$NAME:$command" >&2
# shellcheck disable=SC2029
ssh -n "$user@$address" "$remote"
