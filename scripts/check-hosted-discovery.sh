#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# The webmail origin can serve valid XML while the email domain serves its
# website at that same path. Check both hosted domains from outside t02.
discovery_failed=0
for domain in golia.ai golia.jp; do
    if ! python3 deploy/self-host/check-client-settings.py --mail-apps "$domain" mail.golia.ai; then
        discovery_failed=1
    fi
    if ! python3 deploy/self-host/check-client-settings.py --discover "$domain" mail.golia.ai; then
        discovery_failed=1
    fi
    if ! python3 deploy/self-host/check-client-settings.py --outlook-mailhost "$domain" mail.golia.ai; then
        discovery_failed=1
    fi
    if ! python3 deploy/self-host/check-client-settings.py --outlook-discovery "$domain" mail.golia.ai; then
        discovery_failed=1
    fi
done
# Check DAV through the public HTTPS proxy as well as the origin probe.
if ! python3 deploy/self-host/check-dav.py mail.golia.ai; then
    discovery_failed=1
fi
if [ "$discovery_failed" = 1 ]; then
    echo "Public client discovery failed. See the failing URLs above." >&2
    exit 1
fi
