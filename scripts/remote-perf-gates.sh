#!/usr/bin/env bash
# remote-perf-gates.sh — run perf-gates.sh on the benchmark machine.
#
# The perf budgets are measured on mini3, the machine kept for
# benchmarks, under `bench-lock bench`: nothing else runs there while the
# lock is held, and the release build the gates need is made under the
# same lock, so a build queued behind another benchmark cannot hold the
# gates up. The workstation is no place for them: a dozen sessions share
# it and its load moves with theirs. Budgets measured on one machine say
# nothing about another; if the machine changes, measure them again.
#
# The tree synced is the working tree, which direct-deploy.sh requires to
# be clean at HEAD. Arguments go to perf-gates.sh. The exit status is
# perf-gates.sh's; 75 means the gates could not be judged (the bench lock
# or a quiet machine did not come in time), which is neither a pass nor a
# regression.
#
# Environment:
#   PERF_HOST            the benchmark machine (default mini3)
#   PERF_GATE_MAX_LOAD   passed on (default 6, half of mini3's cores)
#   PERF_LOCK_WAIT       seconds to wait for the bench lock (default 3600)
#   REMOTE_SYNC          remote-sync to use
set -euo pipefail

cd "$(dirname "$0")/.."
HOST=${PERF_HOST:-mini3}
WAIT=${PERF_LOCK_WAIT:-3600}
SYNC=${REMOTE_SYNC:-"$HOME/workspace/goliajp/golia-claude-configs/bin/remote-sync"}
NAME=mailrs-perf

"$SYNC" "$HOST" --name "$NAME" --max-wait "$WAIT" >&2
read -r user address < "${XDG_CACHE_HOME:-$HOME/.cache}/remote-sync/devices/$HOST"

args=
if [ $# -gt 0 ]; then printf -v args ' %q' "$@"; fi
printf -v load '%q' "${PERF_GATE_MAX_LOAD:-6}"
# a non-login ssh shell lacks cargo's and Homebrew's paths
remote="[ -f ~/.cargo/env ] && . ~/.cargo/env;"
# shellcheck disable=SC2016 # expanded by the runner's shell
remote+=' export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH";'
remote+=" cd work/$NAME && exec /usr/local/bin/bench-lock bench --max-wait $WAIT"
remote+=" --key mailrs:perf:gates --until '+60m mailrs perf gates'"
remote+=" env PERF_GATE_MAX_LOAD=$load ./scripts/perf-gates.sh$args"
echo "    perf gates on $HOST:~/work/$NAME (bench lock, up to ${WAIT}s to wait)" >&2
# shellcheck disable=SC2029
ssh -n "$user@$address" "$remote"
