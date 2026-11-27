#!/usr/bin/env bash
# Check the committed web types before the web build regenerates them,
# and verify the shared actions, translations and fixtures across clients.
set -euo pipefail
cd "$(dirname "$0")/.."

./scripts/check-api-drift.sh
./scripts/check-web-types.sh
./scripts/check-android-l10n.sh
./scripts/check-action-parity.sh
./scripts/check-wording.sh
./scripts/check-markdown-samples.sh
./scripts/check-tracker-parity.sh
./scripts/check-callback-numbers.sh
