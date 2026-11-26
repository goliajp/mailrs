#!/usr/bin/env bash
# Known-vulnerability check over every tracked lockfile, against the OSV
# database, which carries GitHub's advisories (GHSA) as well as RustSec's.
# cargo audit reads RustSec alone and treats "unsound" advisories as
# warnings, so advisories GitHub alone published, and npm packages, went
# past the gate unseen. Accepted findings, each with its reason, live in
# osv-scanner.toml.
#
#   brew install osv-scanner
set -euo pipefail
cd "$(dirname "$0")/.."

source scripts/release-repo.sh
if [[ $RELEASE_VCS == alt ]]; then
    files=$(release_read_tree ls-tree -r --name-only HEAD)
else
    files=$(git ls-files)
fi
args=()
while IFS= read -r f; do
    case "${f##*/}" in Cargo.lock|bun.lock) args+=(--lockfile "$f") ;; esac
done <<< "$files"
if [[ ${#args[@]} == 0 ]]; then echo "No tracked lockfiles found" >&2; exit 1; fi

echo "==> osv-scanner over ${#args[@]} lockfile argument(s)"
osv-scanner scan --config osv-scanner.toml "${args[@]}"
