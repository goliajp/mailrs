#!/usr/bin/env bash
# ios-build.sh — generate, build, test, and optionally run the iOS app.
#
# Usage:
#   ./scripts/ios-build.sh              # generate + build + test
#   ./scripts/ios-build.sh run          # ... then install and launch on sim-mailrs
#   ./scripts/ios-build.sh device       # build signed, install and launch on a
#                                       # paired iPhone (skips the simulator suite)
#
# The simulator is a named device, not "whatever is booted": a shared
# simulator accumulates other projects' state, and a login screen that
# behaves differently because some other app left a cookie is not a
# problem worth debugging twice.
set -euo pipefail
cd "$(dirname "$0")/.."

# Two devices, because there are two designs. `PadRootView` is chosen
# on the horizontal size class, so the iPad layout is only ever reached
# on a device that has one — running its tests on the phone simulator
# would exercise the phone's screens and report the iPad green.
SIM_NAME="sim-mailrs"
DEVICE_TYPE="com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"
if [ "${1:-}" = "ipad" ]; then
    SIM_NAME="sim-mailrs-ipad"
    DEVICE_TYPE="com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M5-12GB"
fi
BUNDLE_ID="jp.golia.mailrs"

cd ios

# A paired phone, signed with the GOLIA K.K. team's Apple Development
# certificate. The certificate is `CN=Apple Development: HAO LI (…)`,
# `OU=KF79DRC524`, `O=GOLIA K.K.` — the common name is the person, which
# is why reading `security find-identity` alone made it look as though
# the team had no iOS certificate at all. It has one.
if [ "${1:-}" = "device" ]; then
    xcodegen generate --spec project.yml
    # JSON, not the table: device names contain spaces ("panda's
    # iphone"), so positional awk over the columns picks the wrong field
    # and asks CoreDevice for a device called "iPhone".
    # Paired is not present: devicectl keeps listing a phone that was
    # unplugged an hour ago, and the build then fails at install with a
    # CoreDevice "unable to locate" that reads like a tooling bug. The
    # tunnel state is what says the phone is actually here. Simulators
    # are listed too, paired and all, so only a physical device counts,
    # and xcodebuild names it by its hardware UDID.
    DEVICE=$(xcrun devicectl list devices --json-output - 2>/dev/null | python3 -c "
import json, sys
devices = json.load(sys.stdin)['result']['devices']
here = [d for d in devices
        if d.get('hardwareProperties', {}).get('reality') == 'physical'
        and d.get('connectionProperties', {}).get('pairingState') == 'paired'
        and d.get('connectionProperties', {}).get('tunnelState') != 'unavailable']
print(here[0]['hardwareProperties']['udid'] if here else '')
")
    if [ -z "$DEVICE" ]; then
        echo "!! no reachable paired iPhone found."
        echo "!! Plug the phone in (or put it on this network with Wi-Fi debugging on)."
        exit 1
    fi
    echo "==> device $DEVICE"
    # `-allowProvisioningUpdates` so Xcode may fetch a profile that
    # matches the entitlements, instead of signing with whatever it
    # cached. Without it the first push-enabled build installed happily
    # and silently *without* `aps-environment`: the profile predated the
    # capability, and an app missing that entitlement does not fail —
    # it just never receives a notification.
    device_log=$(mktemp -t mailrs-ios-device-build)
    if xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -allowProvisioningUpdates \
        -destination "platform=iOS,id=$DEVICE" -derivedDataPath /tmp/mailrs-device build > "$device_log" 2>&1; then
        grep -E "Signing Identity|\*\* BUILD" "$device_log" || true
        rm -f "$device_log"
    else
        status=$?
        tail -40 "$device_log" >&2
        echo "!! device build failed; full log: $device_log" >&2
        exit "$status"
    fi
    # What was actually signed, not what was asked for. The entitlement
    # is the whole feature; a build without it is indistinguishable from
    # a server that is not sending.
    if ! codesign -d --entitlements - \
        /tmp/mailrs-device/Build/Products/Debug-iphoneos/Mailrs.app 2>/dev/null \
        | grep -q "aps-environment"; then
        echo "!! signed without aps-environment — push will not arrive."
        echo "!! The App ID needs the Push Notifications capability, and"
        echo "!! Xcode needs a profile issued after it was added."
        exit 1
    fi
    APP=/tmp/mailrs-device/Build/Products/Debug-iphoneos/Mailrs.app
    [ -d "$APP" ] || { echo "!! no built app at $APP"; exit 1; }
    xcrun devicectl device install app --device "$DEVICE" "$APP" | grep -E "bundleID|Error"
    xcrun devicectl device process launch --device "$DEVICE" "$BUNDLE_ID" | tail -1
    exit 0
fi

# Costs milliseconds and compiles nothing, so it runs before the build
# rather than after a ten-minute suite.
../scripts/check-ios-l10n.sh

echo "==> [1/3] xcodegen"
xcodegen generate --spec project.yml

# The device is created on demand so a fresh checkout needs no setup step.
UDID=""
disposable_simulator=0
if [ "${1:-}" = "self-host" ]; then
    : "${MAILRS_INSTALL_CA:?missing installation CA}"
    : "${TEST_RUNNER_MAILRS_INSTALL_ORIGIN:?missing installation URL}"
    : "${TEST_RUNNER_MAILRS_INSTALL_PASSWORD:?missing installation test password}"
    # Installing a private CA changes the simulator's trust store.
    SIM_NAME="sim-mailrs-install-$$"
    disposable_simulator=1
else
    UDID=$(xcrun simctl list devices -j \
      | python3 -c "import json,sys;d=json.load(sys.stdin)['devices'];print(next((x['udid'] for v in d.values() for x in v if x['name']=='$SIM_NAME'),''))")
fi
if [ -z "$UDID" ]; then
    RUNTIME=$(xcrun simctl list runtimes -j \
      | python3 -c "import json,sys;r=[x for x in json.load(sys.stdin)['runtimes'] if x['isAvailable'] and 'iOS' in x['name']];print(r[-1]['identifier'] if r else '')")
    [ -n "$RUNTIME" ] || { echo "!! no iOS simulator runtime installed"; exit 1; }
    UDID=$(xcrun simctl create "$SIM_NAME" "$DEVICE_TYPE" "$RUNTIME")
    echo "==> created $SIM_NAME ($UDID)"
fi
echo "==> $SIM_NAME = $UDID"

simulator_started=0
boot_simulator() {
    if xcrun simctl boot "$UDID" 2>/dev/null; then
        simulator_started=1
    fi
    xcrun simctl bootstatus "$UDID"
}
stop_owned_simulator() {
    if [ "$simulator_started" = 1 ]; then
        xcrun simctl shutdown "$UDID" || echo "!! could not shut down $SIM_NAME ($UDID)" >&2
    fi
    if [ "$disposable_simulator" = 1 ]; then
        xcrun simctl delete "$UDID" || echo "!! could not remove $SIM_NAME ($UDID)" >&2
    fi
}
trap stop_owned_simulator EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# This lane talks to a disposable installation through its HTTPS proxy.
if [ "${1:-}" = "self-host" ]; then
    boot_simulator
    xcrun simctl keychain "$UDID" add-root-cert "$MAILRS_INSTALL_CA"
    xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -destination "id=$UDID" \
        -parallel-testing-enabled NO -only-testing:MailrsUITests/SelfHostedMailTests test
    exit 0
fi

echo "==> [2/3] build"
# The status comes from xcodebuild, not from the filter — the same
# defect the test step had, where a pipeline's status is its last
# command's and `|| true` swallows even that. A build that fails here
# used to fall through into a test run whose failure said nothing about
# the compile error that caused it.
BUILD_LOG=/tmp/mailrs-ios-build.log
BUILD_STATUS=0
xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -destination "id=$UDID" build \
  > "$BUILD_LOG" 2>&1 || BUILD_STATUS=$?
grep -E "error:|warning:|\*\* BUILD" "$BUILD_LOG" || true
if [ "$BUILD_STATUS" -ne 0 ]; then
    echo "!! build failed (xcodebuild exit $BUILD_STATUS); full log: $BUILD_LOG"
    exit "$BUILD_STATUS"
fi

# The UI tests drive the app against a stub, and the script owns its
# lifetime. Left to the operator it is simply absent on the run that
# matters, and the suite reports "inbox never listed" — which reads like
# an app bug and is not one.
# --- the stub is shared, so say who is using it ------------------------
#
# Both suites drive `ios/Testing/stub-api.py` on the same port, and the
# iOS lane used to `pkill` it before starting — for a good reason (a
# stale stub without `/debug/fetched` made an assertion read `[]` and
# look like the app had not fetched anything). The cost was invisible:
# an iOS run started beside an Android run killed the stub out from
# under it, and the Android suite reported **79 failures across every
# test**, all of them "the server refused the sign-in: unexpected end
# of stream". Nothing in that output pointed at the real cause.
#
# A lock turns that into one line. It holds a pid, so a lock left by a
# crashed run is not a lock at all.
STUB_LOCK=/tmp/mailrs-stub.lock
# the stubs record their pids here, shared with android-build.sh; a
# leftover is stopped by that pid, never by matching command lines
STUB_PIDFILE=/tmp/mailrs-stub-api.pid
MAIL_STUB_PIDFILE=/tmp/mailrs-tls-stub.pid
stop_recorded() {
    if [ -f "$1" ]; then
        kill "$(cat "$1")" 2>/dev/null || true
        rm -f "$1"
        sleep 0.2
    fi
}
claim_stub_or_refuse() {
    if [ -f "$STUB_LOCK" ]; then
        holder=$(cat "$STUB_LOCK" 2>/dev/null || echo "")
        if [ -n "$holder" ] && kill -0 "$holder" 2>/dev/null; then
            echo "!! the test stub is in use by pid $holder — the other suite is running." >&2
            echo "!! run them one at a time: killing it now would fail every test in that run." >&2
            exit 1
        fi
    fi
    echo $$ > "$STUB_LOCK"
}
release_stub_lock() {
    [ -f "$STUB_LOCK" ] && [ "$(cat "$STUB_LOCK" 2>/dev/null)" = "$$" ] && rm -f "$STUB_LOCK"
    return 0
}

STUB_PORT=6039
echo "==> [3/3] test (stub on :$STUB_PORT)"
# Kill first, then start. Reusing whatever already holds the port means
# testing against whatever build of the stub that process happens to be:
# a stale one without `/debug/fetched` made the attachment-index
# assertion read `[]` and look like the app had not fetched anything.
claim_stub_or_refuse
stop_recorded "$STUB_PIDFILE"
python3 Testing/stub-api.py "$STUB_PORT" >/tmp/mailrs-ios-stub.log 2>&1 &
STUB_PID=$!
echo "$STUB_PID" > "$STUB_PIDFILE"
trap 'stop_recorded "$STUB_PIDFILE"; stop_owned_simulator; release_stub_lock' EXIT
for _ in $(seq 1 20); do
    curl -fsS -o /dev/null "http://127.0.0.1:$STUB_PORT/api/conversations" && break
    sleep 0.25
done
if ! curl -fsS -o /dev/null "http://127.0.0.1:$STUB_PORT/api/conversations"; then
    echo "!! stub did not come up on :$STUB_PORT — see /tmp/mailrs-ios-stub.log"
    exit 1
fi

# --- a mail server over real TLS ---------------------------------
#
# Everything this repo asserts about IMAP and SMTP is asserted against
# a *scripted transport*: a fake that hands the session lines from a
# list. That covers the conversation and nothing under it — the TLS
# handshake, the certificate check, the socket's framing, and the
# `UpgradableTransport` that STARTTLS needs, which had never been run
# at all.
#
# The app is **not** modified to reach this. It validates the
# certificate exactly as it does in production; what changes is that
# the *simulator* has been given a root to trust, which is what
# `simctl keychain add-root-cert` is for. Generated per run, trusted by
# one simulator, gone with the next `keychain reset`.
CERT_DIR=/tmp/mailrs-test-ca
MAIL_STUB_IMAPS=9993
MAIL_STUB_SUBMISSION=9587
MAIL_STUB_UNTRUSTED=9994
MAIL_STUB_PROBE=9995
Testing/make-test-ca.sh "$CERT_DIR" >/dev/null
# Booted first: the keychain belongs to a running device, and on a
# shut-down one `add-root-cert` fails with "Unable to lookup in current
# state" — which reads like a certificate problem and is not one.
boot_simulator
xcrun simctl keychain "$UDID" add-root-cert "$CERT_DIR/ca.pem"
stop_recorded "$MAIL_STUB_PIDFILE"
python3 Testing/tls-mail-stub.py "$CERT_DIR" \
    --imaps "$MAIL_STUB_IMAPS" --submission "$MAIL_STUB_SUBMISSION" \
    --imaps-untrusted "$MAIL_STUB_UNTRUSTED" --probe "$MAIL_STUB_PROBE" \
    >/tmp/mailrs-tls-stub.log 2>&1 &
MAIL_STUB_PID=$!
echo "$MAIL_STUB_PID" > "$MAIL_STUB_PIDFILE"
trap 'stop_recorded "$STUB_PIDFILE"; stop_recorded "$MAIL_STUB_PIDFILE"; stop_owned_simulator; release_stub_lock' EXIT
for _ in $(seq 1 20); do
    nc -z 127.0.0.1 "$MAIL_STUB_IMAPS" 2>/dev/null && break
    sleep 0.25
done
if ! nc -z 127.0.0.1 "$MAIL_STUB_IMAPS" 2>/dev/null; then
    echo "!! TLS mail stub did not come up — see /tmp/mailrs-tls-stub.log"
    exit 1
fi

# An optional second argument narrows the run:
#   ./scripts/ios-build.sh test MailrsUITests/TriageFlowTests
# Isolating a failure is how you tell a real one from a flake, and the
# way to do that is *through this script* — it owns the stub's lifetime
# and the simulator's. Reaching for `xcodebuild` directly to run one
# test is what left CoreSimulatorService dead and the simulator
# unusable on 2026-08-11.
ONLY=""
if [ -n "${2:-}" ]; then
    ONLY="-only-testing:$2"
    echo "    (only $2)"
elif [ "${1:-}" = "ipad" ]; then
    # The iPad lane runs the iPad's own screens. The rest of the suite
    # is the phone's and is run by the default lane; running it here
    # twice would double a twenty-minute suite to say the same thing.
    ONLY="-only-testing:MailrsUITests/PadFlowTests"
    echo "    (iPad: PadFlowTests)"
else
    # **And the phone lane excludes them.** `-only-testing` on the iPad
    # side is not enough on its own: the default lane runs the whole
    # bundle, so it ran the iPad's screens on a phone, where
    # `PadLayout.splits` is false and they cannot pass. Six red tests
    # that were a lane boundary, not a defect — and the kind of red
    # that teaches people to skim the list.
    ONLY="-skip-testing:MailrsUITests/PadFlowTests"
fi
# **The status comes from xcodebuild, not from the filter.** This was
# `xcodebuild … | grep … || true`, and a pipeline's status is its last
# command's: the script exited 0 whether the tests passed or failed, so
# a run could only ever be read by eye. It was read by eye, and the
# grep it was read with (`✘`) does not match a test that *crashes* —
# swift-testing reports those under `Failing tests:` with no `✘` at all,
# and prints `Suite … passed` above them. Four crashed tests read as
# green on 2026-08-24.
TEST_LOG=/tmp/mailrs-ios-test.log
TEST_STATUS=0
# ITERATIONS=20 runs each selected test twenty times in one build, which is
# how a failure seen once in a full run is shown to be gone or reproduced.
REPEAT=""
if [ -n "${ITERATIONS:-}" ]; then
    REPEAT="-test-iterations $ITERATIONS"
    echo "    ($ITERATIONS iterations)"
fi
# shellcheck disable=SC2086 # ONLY and REPEAT are flags or nothing, not word lists
xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -destination "id=$UDID" $ONLY $REPEAT test \
  > "$TEST_LOG" 2>&1 || TEST_STATUS=$?
grep -E '✔|✘|error:|\*\* TEST|Test skipped -|Test Case .* failed \(|Test Suite .* (passed|failed) at |Executed [0-9]+ tests?,' "$TEST_LOG" || true
if [ "$TEST_STATUS" -ne 0 ]; then
    echo "!! tests failed (xcodebuild exit $TEST_STATUS)"
    # The crash list, which no ✔/✘ line carries.
    grep -A20 "Failing tests:" "$TEST_LOG" || true
    echo "!! full log: $TEST_LOG"
    exit "$TEST_STATUS"
fi

if [ "${1:-}" = "run" ]; then
    # `-showBuildSettings` rather than `find` over DerivedData: the path
    # carries a per-configuration hash, and globbing for the newest .app
    # picks up another project's build often enough to waste an evening.
    APP_DIR=$(xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -destination "id=$UDID" \
      -showBuildSettings 2>/dev/null | awk -F' = ' '/ BUILT_PRODUCTS_DIR /{print $2; exit}')
    APP_NAME=$(xcodebuild -project Mailrs.xcodeproj -scheme Mailrs -destination "id=$UDID" \
      -showBuildSettings 2>/dev/null | awk -F' = ' '/ FULL_PRODUCT_NAME /{print $2; exit}')
    xcrun simctl install "$UDID" "$APP_DIR/$APP_NAME"
    xcrun simctl launch "$UDID" "$BUNDLE_ID"
    open -a Simulator
    simulator_started=0  # Leave the launched app available for interactive use.
    echo "==> launched $BUNDLE_ID on $SIM_NAME"
fi
