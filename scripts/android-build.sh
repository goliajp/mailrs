#!/usr/bin/env bash
# android-build.sh — build, test, and optionally install the Android app.
#
# The sibling of `ios-build.sh`, and deliberately the same shape: one
# named device rather than "whatever is attached", the same stub around
# the UI tests, and a build that fails on a warning.
#
# Usage:
#   ./scripts/android-build.sh                # build + unit + instrumented
#   ./scripts/android-build.sh build          # compile only
#   ./scripts/android-build.sh check          # lint + unit tests (no device)
#   ./scripts/android-build.sh release        # signed APK and Android App Bundle
#   ./scripts/android-build.sh device         # install on the phone
#   ./scripts/android-build.sh test <filter>  # one class or method
#
# Lanes that run tests go to a runner, not the workstation:
#   RUNNER_NEEDS=android+jdk21 RUNNER_NAME=mailrs-android-test \
#     ./scripts/runner-run.sh env JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64 \
#     ./scripts/android-build.sh check
# (lint needs JDK 21 or newer; a Linux runner's default java is 17)
# and the emulator lanes with RUNNER_KIND=gui RUNNER_PLATFORM=macos-arm64.
#
# The emulator is a named device, not "whatever is booted": a shared
# emulator accumulates other projects' state, and this repo already
# borrowed smix's `sim-smix-android-01` once. `sim-mailrs-android` is
# ours, API 36, created because `avdmanager` cannot read the newer
# system images at all — their `<api-level>` is `36.1` and it parses
# integers, so the AVD is two ini files written by hand.
#
# The phone is `panda` in smix's registry. `adb install` against a
# physical serial is blocked by this machine's adb guard, and rightly:
# an unpinned mutation reaches whatever is plugged in. smix takes the
# device up front, which is the same discipline.
set -euo pipefail
cd "$(dirname "$0")/.."

MODE="${1:-all}"
FILTER="${2:-}"
EMULATOR_SERIAL="emulator-5570"
SMIX_EMULATOR="mailrs-android"
SMIX_PHONE="panda"
STUB_PORT=6039
# The TLS mail stub's ports, and where its certificates are generated.
CERT_DIR=/tmp/mailrs-test-ca
MAIL_STUB_IMAPS=9993
MAIL_STUB_SUBMISSION=9587
MAIL_STUB_UNTRUSTED=9994
MAIL_STUB_PROBE=9995
MAIL_STUB_PID=""
EMULATOR_PID=""
shot_run=""
# the stubs record their pids here, shared with the iOS scripts; a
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
APK="android/app/build/outputs/apk/debug/app-debug.apk"

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

say() { printf '==> %s\n' "$*"; }

# --- the stub -----------------------------------------------------
#
# `ios/Testing/stub-api.py`, shared rather than copied: a second stub
# would be a second opinion about what the Rust handlers send, and the
# reason that file exists is to make a client model that disagrees with
# the server fail here instead of in somebody's inbox.
#
# It binds 127.0.0.1, which the emulator reaches as 10.0.2.2 — that is
# what that address means. It also silences its own request log, so an
# empty `/tmp/mailrs-stub.log` is by design and not evidence of
# anything; if you want to know whether the tests really reach it, stop
# it and watch two of them go red.
STUB_PID=""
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
. scripts/mobile-stub-lock.sh
. scripts/runner-lock.sh

# A developer may already have forwards on a running emulator. Restore each
# prior destination only while our own mapping is still installed.
reverse_changes=()
test_ca_updated=0
forward_port() {
    local remote="tcp:$1" local_port="tcp:$2" previous
    previous=$(adb -s "$EMULATOR_SERIAL" reverse --list | awk -v port="$remote" '$2 == port { print $3 }')
    if [ "$previous" = "$local_port" ]; then
        return 0
    fi
    adb -s "$EMULATOR_SERIAL" reverse "$remote" "$local_port" >/dev/null
    reverse_changes+=("$remote $local_port $previous")
}

restore_forwards() {
    local i remote installed previous current
    for ((i=${#reverse_changes[@]}-1; i>=0; i--)); do
        read -r remote installed previous <<< "${reverse_changes[i]}"
        current=$(adb -s "$EMULATOR_SERIAL" reverse --list 2>/dev/null | awk -v port="$remote" '$2 == port { print $3 }') || continue
        [ "$current" = "$installed" ] || continue
        if [ -n "$previous" ]; then
            adb -s "$EMULATOR_SERIAL" reverse "$remote" "$previous" >/dev/null || true
        else
            adb -s "$EMULATOR_SERIAL" reverse --remove "$remote" >/dev/null || true
        fi
    done
}

start_stub() {
    # the lock is ours, so a stub still recorded is a crashed run's: stop
    # it by its pid and start this build of the stub
    stop_recorded "$STUB_PIDFILE"
    local host_port=""
    python3 ios/Testing/stub-api.py 0 > /tmp/mailrs-stub.log 2>&1 &
    STUB_PID=$!
    echo "$STUB_PID" > "$STUB_PIDFILE"
    for _ in $(seq 1 30); do
        if ! kill -0 "$STUB_PID" 2>/dev/null; then
            echo "!! HTTP fixture exited; see /tmp/mailrs-stub.log" >&2
            return 1
        fi
        host_port=$(head -n 1 /tmp/mailrs-stub.log)
        if [[ $host_port =~ ^[0-9]+$ ]] && curl -fsS -o /dev/null --max-time 1 "http://127.0.0.1:$host_port/debug/fetched"; then
            break
        fi
        host_port=""
        sleep 0.2
    done
    if [ -z "$host_port" ]; then
        echo "!! HTTP fixture did not become ready; see /tmp/mailrs-stub.log" >&2
        return 1
    fi
    forward_port "$STUB_PORT" "$host_port"
    say "HTTP fixture ready on emulator port $STUB_PORT (pid $STUB_PID)"

    # --- a mail server over real TLS -----------------------------
    #
    # Everything this repo asserts about IMAP and SMTP is asserted
    # against a scripted transport: a fake that hands the session lines
    # from a list. That covers the conversation and nothing under it —
    # the TLS handshake, the certificate check, the socket's framing.
    # On iOS the same gap hid a real defect (a refused handshake left
    # the client waiting forever rather than failing), and a fake has
    # no handshake to refuse.
    #
    # The app is **not** modified to reach this. It validates the
    # certificate as it always does; the *debug build* is told to trust
    # one more authority, via `debug-overrides` in
    # `src/debug/res/xml/network_security_config.xml`, which the
    # platform ignores in a release build. The certificate is generated
    # per run and is not in git.
    ios/Testing/make-test-ca.sh "$CERT_DIR" >/dev/null
    mkdir -p android/app/src/debug/res/raw
    cp "$CERT_DIR/ca.pem" android/app/src/debug/res/raw/mailrs_test_ca.pem
    if [ -n "${MAILRS_ANDROID_TEST_CA:-}" ]; then
        test_ca_updated=1
        cat "$MAILRS_ANDROID_TEST_CA" >> android/app/src/debug/res/raw/mailrs_test_ca.pem
        forward_port "$MAILRS_ANDROID_HTTPS_PORT" "$MAILRS_ANDROID_HTTPS_PORT"
    fi
    stop_recorded "$MAIL_STUB_PIDFILE"
    python3 ios/Testing/tls-mail-stub.py "$CERT_DIR" \
        --imaps "$MAIL_STUB_IMAPS" --submission "$MAIL_STUB_SUBMISSION" \
        --imaps-untrusted "$MAIL_STUB_UNTRUSTED" --probe "$MAIL_STUB_PROBE" \
        >/tmp/mailrs-tls-stub.log 2>&1 &
    MAIL_STUB_PID=$!
    echo "$MAIL_STUB_PID" > "$MAIL_STUB_PIDFILE"
    wait_for_mobile_tls_stub "$MAIL_STUB_PID" /tmp/mailrs-tls-stub.log
    if adb devices | grep -q "^$EMULATOR_SERIAL[[:space:]]*device"; then
        for p in "$MAIL_STUB_IMAPS" "$MAIL_STUB_SUBMISSION" "$MAIL_STUB_UNTRUSTED" \
                 "$MAIL_STUB_PROBE"; do
            forward_port "$p" "$p"
        done
    fi
    say "tls mail stub up (imaps $MAIL_STUB_IMAPS, submission $MAIL_STUB_SUBMISSION)"
}
stop_stub() {
    [ -n "$STUB_PID" ] && stop_recorded "$STUB_PIDFILE"
    [ -n "$MAIL_STUB_PID" ] && stop_recorded "$MAIL_STUB_PIDFILE"
    mobile_stub_lock release
}
finish_run() {
    if [ -n "$shot_run" ]; then
        adb -s "$EMULATOR_SERIAL" shell rm -rf "/data/local/tmp/mailrs-shots-$shot_run" || true
    fi
    restore_forwards
    if [ "$test_ca_updated" = 1 ]; then
        cp "$CERT_DIR/ca.pem" android/app/src/debug/res/raw/mailrs_test_ca.pem
    fi
    if [ -n "$EMULATOR_PID" ]; then
        say "stopping sim-mailrs-android (pid $EMULATOR_PID)"
        kill "$EMULATOR_PID" 2>/dev/null || true
        wait "$EMULATOR_PID" 2>/dev/null || true
    fi
    stop_stub
}
trap finish_run EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

emulator_up() {
    mobile_stub_lock claim
    if [ "$(adb -s "$EMULATOR_SERIAL" get-state 2>/dev/null || true)" = "device" ]; then
        avd=$(adb -s "$EMULATOR_SERIAL" emu avd name | tr -d '\r' | head -n 1)
        if [ "$avd" != "sim-mailrs-android" ]; then
            echo "!! $EMULATOR_SERIAL belongs to $avd" >&2
            return 1
        fi
        say "using running $avd"
    else
        say "starting sim-mailrs-android headless"
        "$ANDROID_HOME/emulator/emulator" -avd sim-mailrs-android -no-window \
            -no-snapshot-save -port "${EMULATOR_SERIAL#emulator-}" > /tmp/mailrs-emulator.log 2>&1 &
        EMULATOR_PID=$!
    fi
    for _ in $(seq 1 60); do
        if [ -n "$EMULATOR_PID" ] && ! kill -0 "$EMULATOR_PID" 2>/dev/null; then
            echo "!! emulator exited during startup; see /tmp/mailrs-emulator.log" >&2
            return 1
        fi
        [ "$(adb -s "$EMULATOR_SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && return 0
        sleep 5
    done
    echo "!! $EMULATOR_SERIAL did not finish booting" >&2
    return 1
}

# Costs milliseconds and compiles nothing, so it runs before the build
# rather than after a ten-minute suite — as ios-build.sh does its own.
./scripts/check-android-l10n.sh

# Run Gradle on a recent JDK (verified with JDK 27). Android lint's
# Kotlin analysis uses JDK collection methods unavailable in JDK 17.
check_android() {
    (cd android && runner_lock heavy mailrs:android:build ./gradlew :app:lintDebug :app:testDebugUnitTest)
}

case "$MODE" in
    check)
        check_android
        ;;

    build)
        say "[1/1] assemble"
        (cd android && runner_lock heavy mailrs:android:build ./gradlew :app:assembleDebug)
        ;;

    device)
        say "[1/2] assemble"
        (cd android && runner_lock heavy mailrs:android:build ./gradlew :app:assembleDebug)
        say "[2/2] install on $SMIX_PHONE"
        smix sim install "$SMIX_PHONE" "$APK"
        echo "    unlock the phone and open Mailrs"
        ;;

    test)
        emulator_up
        start_stub
        say "instrumented: ${FILTER:-all}"
        test_args=(:app:connectedDebugAndroidTest)
        if [ -n "$FILTER" ]; then
            test_args+=("-Pandroid.testInstrumentationRunnerArguments.class=$FILTER")
        fi
        if [ -n "${MAILRS_SHOTS:-}" ]; then
            test_args+=("-Pandroid.testInstrumentationRunnerArguments.shots=true")
        fi
        if [ -n "${MAILRS_CHECK_SCREENSHOTS:-}" ]; then
            shot_run=$(uuidgen)
            test_args+=("-Pandroid.testInstrumentationRunnerArguments.shotRun=$shot_run")
        fi
        (cd android && runner_lock heavy mailrs:android:build ./gradlew :app:assembleDebug :app:assembleDebugAndroidTest)
        (cd android && ANDROID_SERIAL="$EMULATOR_SERIAL" runner_lock gui mailrs:android:test ./gradlew "${test_args[@]}")
        if [ -n "$shot_run" ]; then
            mkdir -p "$MAILRS_CHECK_SCREENSHOTS"
            adb -s "$EMULATOR_SERIAL" pull "/data/local/tmp/mailrs-shots-$shot_run/." "$MAILRS_CHECK_SCREENSHOTS"
        fi
        ;;

    all)
        say "[1/3] assemble (warnings are errors)"
        (cd android && runner_lock heavy mailrs:android:build ./gradlew :app:assembleDebug :app:assembleDebugAndroidTest)
        say "[2/3] lint and unit tests"
        check_android
        emulator_up
        start_stub
        say "[3/3] instrumented tests on $EMULATOR_SERIAL"
        (cd android && ANDROID_SERIAL="$EMULATOR_SERIAL" runner_lock gui mailrs:android:test ./gradlew :app:connectedDebugAndroidTest)
        say "installing on $SMIX_EMULATOR"
        smix sim install "$SMIX_EMULATOR" "$APK"
        ;;

    release)
        # Signs with the release key from SecretStore. The key and its
        # password live only in this process's environment and in a 0600
        # file that is removed when the lane ends, whichever way it ends.
        say "[1/2] assemble release"
        source scripts/release-repo.sh
        MAILRS_ANDROID_VERSION_CODE=$(release_read_tree rev-list --count HEAD)
        export MAILRS_ANDROID_VERSION_CODE
        keystore=$(umask 077; mktemp -t mailrs-release-keystore.XXXXXX)
        trap 'rm -f "$keystore"; stop_stub' EXIT
        devops secrets get mailrs.android.release-keystore | tr -d '\n' | base64 -d > "$keystore"
        MAILRS_ANDROID_KEYSTORE_PASSWORD=$(devops secrets get mailrs.android.release-keystore-password | tr -d '\n')
        export MAILRS_ANDROID_KEYSTORE_PASSWORD
        export MAILRS_ANDROID_KEYSTORE_FILE="$keystore"
        (cd android && ./gradlew --no-daemon :app:assembleRelease :app:bundleRelease)
        say "[2/2] verify APK and app bundle signatures"
        out=android/app/build/outputs/apk/release/app-release.apk
        bundle=android/app/build/outputs/bundle/release/app-release.aab
        tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
        "$tools/apksigner" verify --print-certs "$out"
        jarsigner -verify -strict -keystore "$keystore" -storepass:env MAILRS_ANDROID_KEYSTORE_PASSWORD "$bundle" mailrs
        rm -f "$keystore"
        unset MAILRS_ANDROID_KEYSTORE_PASSWORD MAILRS_ANDROID_KEYSTORE_FILE MAILRS_ANDROID_VERSION_CODE
        shasum -a 256 "$out" "$bundle"
        # `sed -n 1p` reads to the end; `head -1` closed the pipe early and
        # pipefail turned the SIGPIPE into exit 141 after a good build
        "$tools/aapt2" dump badging "$out" | sed -n 1p
        ;;

    *)
        echo "usage: $0 [build|check|test <filter>|device|all|release]" >&2
        exit 1
        ;;
esac
