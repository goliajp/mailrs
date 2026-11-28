#!/usr/bin/env bash
# Probe the HTTPS origin used by mail clients after a hosted rollout.
set -euo pipefail
if [[ $# != 0 && $# != 2 ]]; then
    echo "Usage: bash scripts/check-hosted-health.sh [server-version source-commit]" >&2
    exit 2
fi
if [[ $# == 2 && ( -z $1 || ! $2 =~ ^[0-9a-f]{40}$ ) ]]; then
    echo "Supply the server version and full source commit." >&2
    exit 2
fi

origin=https://mail.golia.ai
get() {
    curl --disable --fail --silent --show-error --max-time 10 \
        --header 'Cache-Control: no-cache' --header 'Accept: application/json' "$origin/api/$1"
}

if ! get health | jq -es --arg version "${1:-}" --arg commit "${2:-}" '
    length == 1 and (.[0] |
        .ok == true and .kevy == true and has("pg") and .pg == null and
        ($version == "" or (.version == $version and .commit == $commit)))' >/dev/null; then
    echo "$origin/api/health did not confirm healthy Kevy storage${1:+ for $1 at ${2:-}}." >&2
    exit 1
fi
if ! get readiness | jq -es 'length == 1 and .[0].status == "ready"' >/dev/null; then
    echo "$origin/api/readiness did not confirm mailbox readiness." >&2
    exit 1
fi
echo "$origin reports healthy Kevy storage and mailbox readiness${1:+ for $1 at ${2:-}}."
