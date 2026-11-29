#!/usr/bin/env bash
# ios-testflight.sh — the iPhone/iPad build, on TestFlight.
#
# The sibling of `mac-testflight.sh`, and the same shape: archive,
# sign for distribution, upload through Xcode's signed-in account. One
# app record carries all three platforms (universal purchase), so this
# and the Mac script put builds beside each other rather than into two
# separate apps.
#
# Usage:
#   ./scripts/ios-testflight.sh <version>            # build number 1
#   ./scripts/ios-testflight.sh <version> --export-only  # inspect a signed IPA locally
#   BUILD=3 ./scripts/ios-testflight.sh <version>    # a later upload
#
# App Store Connect refuses a build number it has already seen, and it
# says so **after** the upload rather than before it — so the number
# rises for every upload of the same version.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="${1:?usage: ios-testflight.sh <version>}"
case "$#" in
    1) export_only=false ;;
    2) [[ $2 == --export-only ]] || { echo "unknown option: $2" >&2; exit 2; }
       export_only=true ;;
    *) echo "usage: ios-testflight.sh <version> [--export-only]" >&2; exit 2 ;;
esac
TEAM=KF79DRC524
OUT="/tmp/mailrs-ios-release"
if "$export_only"; then
    OUT=$(mktemp -d "${TMPDIR:-/tmp}/mailrs-ios-export.XXXXXXXX")
fi
ARCHIVE="$OUT/Mailrs.xcarchive"

say() { printf '==> %s\n' "$*"; }
die() { printf '!! %s\n' "$*" >&2; exit 1; }

if ! "$export_only"; then
    rm -rf "$OUT"
    mkdir -p "$OUT"
fi

say "[1/3] xcodegen"
(cd ios && xcodegen generate --spec project.yml >/dev/null)

say "[2/3] archive $VERSION (${BUILD:-1})"
(cd ios && xcodebuild -project Mailrs.xcodeproj -scheme Mailrs \
    -configuration Release -destination "generic/platform=iOS" \
    -archivePath "$ARCHIVE" \
    MARKETING_VERSION="$VERSION" CURRENT_PROJECT_VERSION="${BUILD:-1}" \
    -allowProvisioningUpdates archive) > "$OUT/archive.log" 2>&1 \
    || { grep -E "error:" "$OUT/archive.log" | sort -u | head; die "archive failed: $OUT/archive.log"; }

say "[3/4] export, and check what is in it"
# **Exported first, uploaded second.** `destination: upload` hands the
# build straight to Apple and leaves no file behind, so there is
# nothing to inspect — and the one thing worth inspecting is invisible
# afterwards: an app signed without production `aps-environment`
# installs, runs, and silently receives no push. The archive cannot be
# checked either; it is development-signed and the export is what
# re-signs for distribution. So: export to a file, look at the file,
# then send it.
cat > "$OUT/export.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>method</key><string>app-store-connect</string>
    <key>teamID</key><string>$TEAM</string>
    <key>destination</key><string>export</string>
    <key>manageAppVersionAndBuildNumber</key><false/>
    <key>uploadSymbols</key><true/>
</dict>
</plist>
PLIST
(cd ios && xcodebuild -exportArchive -archivePath "$ARCHIVE" \
    -exportPath "$OUT/ipa" -exportOptionsPlist "$OUT/export.plist" \
    -allowProvisioningUpdates) > "$OUT/export.log" 2>&1 \
    || { grep -iE "error" "$OUT/export.log" | sort -u | head -5; die "export failed: $OUT/export.log"; }

IPA=$(ls "$OUT/ipa"/*.ipa 2>/dev/null | head -1)
[ -n "$IPA" ] || die "the export produced no ipa"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
(cd "$WORK" && unzip -q -o "$IPA" 'Payload/Mailrs.app/*')
APP="$WORK/Payload/Mailrs.app"
[[ $(plutil -extract CFBundleShortVersionString raw "$APP/Info.plist") == "$VERSION" ]] || die "exported version differs from $VERSION"
[[ $(plutil -extract CFBundleVersion raw "$APP/Info.plist") == "${BUILD:-1}" ]] || die "exported build differs from ${BUILD:-1}"
codesign --verify --deep --strict "$APP" || die "invalid app signature"
scripts/check-ios-push-entitlement.sh "$APP" production || die "signed aps-environment must be production"
authority=$(codesign -dvv "$APP" 2>&1 | sed -n '/^Authority=/{p;}' | sed -n '1p')
[[ $authority == "Authority=Apple Distribution:"* ]] || die "missing Apple Distribution signature"
rm -rf "$WORK"
trap - EXIT
say "checked: Apple Distribution, production aps-environment"

if "$export_only"; then
    say "Verified IPA: $IPA"
    exit 0
fi

say "[4/4] upload"
# The send is a second export of the same archive, with `destination`
# flipped to upload. There is no API key here: the account Xcode is
# signed into is what uploads, and that is the only path that uses it.
sed -i "" "s|<string>export</string>|<string>upload</string>|" "$OUT/export.plist"
(cd ios && xcodebuild -exportArchive -archivePath "$ARCHIVE" \
    -exportPath "$OUT/upload" -exportOptionsPlist "$OUT/export.plist" \
    -allowProvisioningUpdates) > "$OUT/upload.log" 2>&1 \
    || {
        grep -iE "error|missingApp|Invalid" "$OUT/upload.log" | sort -u | head -5
        LOGS=$(ls -dt /var/folders/*/*/T/Mailrs*.xcdistributionlogs 2>/dev/null | head -1)
        [ -n "$LOGS" ] && grep -ihE "step failed|error" "$LOGS"/*.log 2>/dev/null | tail -5
        die "upload failed: $OUT/upload.log"
    }
grep -q "Upload succeeded" "$OUT/upload.log" || die "no upload confirmation in $OUT/upload.log"

say "uploaded — App Store Connect is processing it"
grep -E "Upload succeeded|Uploaded" "$OUT/upload.log" | tail -2
