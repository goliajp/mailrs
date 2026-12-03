#!/usr/bin/env bash
# Compare the reviewed v3 authorization inventories to this checkout's dispatchers.
set -euo pipefail
cd "$(dirname "$0")/.."
for inventory in admin-routes mail-commands mcp-tools; do
    python3 "scripts/inventory-$inventory.py" |
        diff -u "docs/management-3.0-$inventory.tsv" -
done
bash scripts/check-core-parity.sh --inventory |
    diff -u docs/management-3.0-core-routes.tsv -
