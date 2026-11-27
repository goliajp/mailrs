#!/bin/sh
# Download the OCR models listed in crates/ocr/models.tsv into a directory
# (default MAILRS_OCR_MODEL_DIR or target/ocr-models), checking each against its sha256. A file
# already there with the right hash is kept.
#
#   scripts/fetch-ocr-models.sh [DIR] [MANIFEST]
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:-${MAILRS_OCR_MODEL_DIR:-$here/target/ocr-models}}
manifest=${2:-$here/crates/ocr/models.tsv}
mkdir -p "$dir"

sha() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

stage=
trap '[ -z "$stage" ] || rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
while IFS="$(printf '\t')" read -r name url want || [ -n "$name" ]; do
    case "$name" in ''|'#'*) continue ;; esac
    if [ -f "$dir/$name" ] && [ "$(sha "$dir/$name")" = "$want" ]; then
        continue
    fi
    # Concurrent builds may populate the same cache. Only publish verified files.
    if [ -z "$stage" ]; then stage=$(mktemp -d "$dir/.ocr-download.XXXXXXXX"); fi
    curl -fsSL --retry 3 -o "$stage/model" "$url"
    got=$(sha "$stage/model")
    if [ "$got" != "$want" ]; then
        echo "fetch-ocr-models: $name has sha256 $got, expected $want" >&2
        exit 1
    fi
    mv "$stage/model" "$dir/$name"
    echo "fetch-ocr-models: $name"
done < "$manifest"
