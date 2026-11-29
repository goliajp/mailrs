#!/usr/bin/env bash
# Check the APNs environment embedded in a signed app or executable.
set -euo pipefail
app=${1:?expected a signed app path}
expected=${2:?expected a development or production environment}
case "$expected" in development|production) ;; *) exit 2 ;; esac
actual=$(codesign -d --xml --entitlements - "$app" 2>/dev/null |
    plutil -extract aps-environment raw -o - -)
[[ $actual == "$expected" ]]
