#!/usr/bin/env bash
# Validate the built site before upload. Supply the SSH command and destination
# after the directory for an origin check, or --public-url URL for the public proxy.
set -euo pipefail
dist=${1:?usage: check-web-bundle.sh DIST [--public-url URL | ssh ... HOST]}
shift
bundle=$(sed -nE '/<script [^>]*type="module"/s@.* src="(/assets/[A-Za-z0-9_-]+\.js)".*@\1@p' "$dist/index.html")
if [[ ! "$bundle" =~ ^/assets/[A-Za-z0-9_-]+\.js$ || ! -s "$dist$bundle" ]]; then
    echo "Cannot identify the built web entry module in $dist/index.html" >&2
    exit 1
fi
if (( $# == 0 )); then exit 0; fi

public_url=
if [[ $1 == --public-url ]]; then
    if [[ $# != 2 || ! $2 =~ ^https?://[^/]+/?$ ]]; then
        echo "Expected --public-url followed by an HTTP or HTTPS origin" >&2
        exit 2
    fi
    public_url=${2%/}
fi

fetch() {
    local path=$1 mode=$2
    shift 2
    local flags=(-fsS --max-time 10)
    if [[ $mode == type ]]; then flags+=(-I -o /dev/null -w '%{content_type}'); fi
    if [[ -n $public_url ]]; then
        curl "${flags[@]}" "$public_url$path"
    else
        local command
        printf -v command '%q ' curl "${flags[@]}" "http://localhost:3103$path"
        "$@" "$command"
    fi
}

for path in / "$bundle"; do
    local_file="$dist$path"
    if [[ "$path" == / ]]; then local_file="$dist/index.html"; fi
    if ! fetch "$path" body "$@" | cmp -s "$local_file" -; then
        echo "Served web file differs from this build or is unavailable: $path" >&2
        exit 1
    fi
done
content_type=$(fetch "$bundle" type "$@")
case "$content_type" in
    application/javascript*|text/javascript*) echo "Verified web entry page and $bundle ($content_type)" ;;
    *) echo "Unexpected content type for $bundle: $content_type" >&2; exit 1 ;;
esac
