#!/usr/bin/env bash
# Validate the built site before upload. Supply the SSH command and destination
# after the directory to compare the files served by the deployed web API.
set -euo pipefail
dist=${1:?usage: check-web-bundle.sh DIST [ssh ... HOST]}
shift
bundle=$(sed -nE '/<script [^>]*type="module"/s@.* src="(/assets/[A-Za-z0-9_-]+\.js)".*@\1@p' "$dist/index.html")
if [[ ! "$bundle" =~ ^/assets/[A-Za-z0-9_-]+\.js$ || ! -s "$dist$bundle" ]]; then
    echo "Cannot identify the built web entry module in $dist/index.html" >&2
    exit 1
fi
if (( $# == 0 )); then exit 0; fi

for path in / "$bundle"; do
    local_file="$dist$path"
    if [[ "$path" == / ]]; then local_file="$dist/index.html"; fi
    if ! "$@" "curl -fsS --max-time 10 'http://localhost:3103$path'" | cmp -s "$local_file" -; then
        echo "Served web file differs from this build or is unavailable: $path" >&2
        exit 1
    fi
done
content_type=$("$@" "curl -fsSI --max-time 10 -o /dev/null -w '%{content_type}' 'http://localhost:3103$bundle'")
case "$content_type" in
    application/javascript*|text/javascript*) echo "Verified web entry page and $bundle ($content_type)" ;;
    *) echo "Unexpected content type for $bundle: $content_type" >&2; exit 1 ;;
esac
