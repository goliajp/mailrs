#!/usr/bin/env bash
# Cargo passes the binary path followed by libtest's arguments.
set -eu
limit=10m
if [[ ${1##*/} =~ ^mailrs_server-[[:xdigit:]]+$ ]]; then
    # This libtest binary contains the dual-backend and mail protocol suites.
    # They contend for real Docker fixtures on a shared runner.
    limit=30m
fi
exec timeout --kill-after=30 "$limit" "$@"
