#!/usr/bin/env bash
# Run on macOS. Ad hoc signatures exercise system tools without a signing identity.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp /usr/bin/true "$work/app"
for environment in development production; do
    plutil -create xml1 "$work/entitlements.plist"
    plutil -insert aps-environment -string "$environment" "$work/entitlements.plist"
    codesign --force --sign - --entitlements "$work/entitlements.plist" "$work/app"
    ./check-ios-push-entitlement.sh "$work/app" "$environment"
    for other in development production; do
        if [[ $other != "$environment" ]] && ./check-ios-push-entitlement.sh "$work/app" "$other"; then
            echo "Accepted $other for a $environment signature" >&2
            exit 1
        fi
    done
done
plutil -remove aps-environment "$work/entitlements.plist"
codesign --force --sign - --entitlements "$work/entitlements.plist" "$work/app"
if ./check-ios-push-entitlement.sh "$work/app" production; then
    echo "Accepted an app without a push entitlement" >&2
    exit 1
fi
