# Shared by the iOS and Android scripts: take the runner's machine lock for
# one step. `runner_lock heavy <key> cmd...` for a build, `runner_lock gui
# <key> cmd...` only for the step that drives a simulator or emulator, so a
# compile never holds the one gui slot other projects' simulator runs wait
# for. On a machine without bench-lock (the workstation, for the paired
# phone lanes) the command runs as is.
runner_lock() {
    local mode=$1 key=$2
    shift 2
    if [ -x /usr/local/bin/bench-lock ]; then
        /usr/local/bin/bench-lock "$mode" --key "$key" "$@"
    else
        "$@"
    fi
}
