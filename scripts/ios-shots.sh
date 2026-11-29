#!/usr/bin/env bash
# ios-shots.sh — photograph the app's screens at a given text size.
#
# The conversation row was broken at the accessibility sizes for the
# whole life of the app and every test passed, because a test reads a
# label and a label is still there when it renders as "A…". The only
# instrument that sees that is an eye; this puts screens in front of one.
#
#   ./scripts/ios-shots.sh                       # default size, dark
#   ./scripts/ios-shots.sh large light           # default size, light
#   ./scripts/ios-shots.sh large dark ja         # Japanese
#   ./scripts/ios-shots.sh accessibility-extra-extra-extra-large
#   ./scripts/ios-shots.sh large light zh-Hans testVerdictPanelAndLinkWarning
#   MAILRS_STUB_REAL=/path/to/messages.json ./scripts/ios-shots.sh large light en testPhotographsRealMail
#
# The optional JSON fixture maps a message key to its subject, sender and
# text or html body. Each entry produces a separate reading-screen image.
#
# Writes PNGs to ios/.shots/ (gitignored — they are pictures of a stub,
# regenerated in a minute, and nothing downstream reads them).
set -euo pipefail
cd "$(dirname "$0")/../ios"

SIZE="${1:-large}"
# Light is half the users and had never been looked at. Second argument
# rather than a second script: the walk is the same walk.
APPEARANCE="${2:-dark}"
# The catalog being complete says nothing about whether the layout
# survives the translations — 件名 is not Subject, and a row that fits
# one may not fit the other.
LANGUAGE="${3:-en}"
# one test of the class, by name; all of them when left out
ONLY="${4:-}"
SIM_NAME="sim-mailrs"
STUB_PORT=6039
OUT="$PWD/.shots"

# The test checks each requested fixture by thread ID, independent of its subject.
fixtures='[]'
if [ "$ONLY" = testPhotographsRealMail ] && [ -z "${MAILRS_STUB_REAL:-}" ]; then
    echo "Set MAILRS_STUB_REAL to the message fixture to photograph." >&2
    exit 1
fi
if [ -n "${MAILRS_STUB_REAL:-}" ]; then
    fixtures=$(python3 - "$MAILRS_STUB_REAL" <<'PYTHON'
import json, sys
with open(sys.argv[1]) as source:
    messages = json.load(source)
if not isinstance(messages, dict) or not messages:
    raise SystemExit("The message fixture must be a nonempty JSON object.")
print(json.dumps([{"key": key, "html": bool((messages[key].get("html") or "").strip())}
                  for key in sorted(messages)]))
PYTHON
    )
fi

UDID=$(xcrun simctl list devices -j \
  | python3 -c "import json,sys;d=json.load(sys.stdin)['devices'];print(next((x['udid'] for v in d.values() for x in v if x['name']=='$SIM_NAME'), ''))")
[ -n "$UDID" ] || { echo "!! no simulator named $SIM_NAME — run ./scripts/ios-build.sh test once"; exit 1; }

. ../scripts/mobile-stub-lock.sh
mobile_stub_lock claim
trap 'mobile_stub_lock release' EXIT
xcodegen generate >/dev/null

# `test`, not `test-without-building`. The faster verb runs whatever
# bundle was built last, so an edit to the test code — a new launch
# argument, a new stop on the walk — silently does not apply, and the
# pictures come back looking exactly like pictures. Light mode was
# photographed dark twice this way.

# The stub the tests read. Killed on the way out whatever happens: a
# leftover listener makes the next run look like it passed against
# yesterday's data.
# The stub is shared with ios-build.sh and android-build.sh: take the
# same pid lock they do, and stop a leftover only by the pid it recorded.
STUB_PIDFILE=/tmp/mailrs-stub-api.pid
if [ -f "$STUB_PIDFILE" ]; then
    kill "$(cat "$STUB_PIDFILE")" 2>/dev/null || true
    sleep 0.2
fi
MAILRS_STUB_REAL="${MAILRS_STUB_REAL:-}" python3 Testing/stub-api.py "$STUB_PORT" >/tmp/mailrs-ios-shots-stub.log 2>&1 &
STUB_PID=$!
echo "$STUB_PID" > "$STUB_PIDFILE"
simulator_started=0
original_size=''
original_appearance=''
staging=''
cleanup() {
    if [ -n "$staging" ]; then rm -rf "$staging"; fi
    kill "$STUB_PID" 2>/dev/null || true
    rm -f "$STUB_PIDFILE"
    if [ -n "$original_size" ]; then
        xcrun simctl ui "$UDID" content_size "$original_size" || echo "Could not restore text size" >&2
    fi
    if [ -n "$original_appearance" ]; then
        xcrun simctl ui "$UDID" appearance "$original_appearance" || echo "Could not restore appearance" >&2
    fi
    if [ "$simulator_started" = 1 ]; then
        xcrun simctl shutdown "$UDID" || echo "Could not shut down $SIM_NAME ($UDID)" >&2
    fi
    mobile_stub_lock release
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for _ in $(seq 1 20); do
    curl -fsS -o /dev/null "http://127.0.0.1:$STUB_PORT/api/conversations" && break
    sleep 0.25
done

if ! kill -0 "$STUB_PID" 2>/dev/null || ! curl -fsS -o /dev/null "http://127.0.0.1:$STUB_PORT/api/conversations"; then
    echo "The screenshot test service could not start on port $STUB_PORT." >&2
    exit 1
fi
if xcrun simctl boot "$UDID" 2>/dev/null; then simulator_started=1; fi
xcrun simctl bootstatus "$UDID"
original_size=$(xcrun simctl ui "$UDID" content_size)
original_appearance=$(xcrun simctl ui "$UDID" appearance)
case "$original_size:$original_appearance" in
    *unknown*|*unsupported*) original_size=''; original_appearance=''; echo "Cannot read simulator UI settings" >&2; exit 1 ;;
esac
xcrun simctl ui "$UDID" content_size "$SIZE"
xcrun simctl ui "$UDID" appearance "$APPEARANCE"

staging=$(mktemp -d "$PWD/.shots-tmp.XXXXXXXX")
RESULT="$staging/shots.xcresult"
exported="$staging/export"
# `TEST_RUNNER_` prefix, not a bare variable. The tests run in a process
# on the simulator, which does not inherit this shell's environment;
# xcodebuild strips the prefix and passes the rest through to the
# runner. Set plainly, the class skipped and the run reported success
# with nothing in the output directory.
TEST_RUNNER_MAILRS_SHOT_FIXTURES="$fixtures" \
TEST_RUNNER_MAILRS_SHOTS=1 TEST_RUNNER_MAILRS_SHOTS_APPEARANCE="$APPEARANCE" \
  TEST_RUNNER_MAILRS_SHOTS_LANGUAGE="$LANGUAGE" xcodebuild -project Mailrs.xcodeproj -scheme Mailrs \
  -destination "id=$UDID" \
  -only-testing:"MailrsUITests/LayoutShotTests${ONLY:+/$ONLY}" \
  -resultBundlePath "$RESULT" \
  test 2>&1 \
  | awk '/✔|✘|error:|\*\* TEST/ { print; fflush() }'

xcrun xcresulttool get test-results summary --path "$RESULT" | python3 -c '
import json, sys
result = json.load(sys.stdin)
print("Screenshot tests: {passedTests} passed, {failedTests} failed, {skippedTests} skipped.".format(**result))
'

mkdir "$exported"
xcrun xcresulttool export attachments --path "$RESULT" --output-path "$exported" >/dev/null

# The exporter names files by a uuid and puts the human name in the
# manifest; renaming here is what makes the directory readable.
python3 - "$exported" <<'PY'
import json, os, re, sys, shutil
out = sys.argv[1]
manifest = os.path.join(out, "manifest.json")
if not os.path.exists(manifest):
    print("!! no manifest — the run produced no attachments")
    raise SystemExit(1)
with open(manifest) as source:
    entries = json.load(source)
for entry in entries:
    screenshots = []
    for att in entry.get("attachments", []):
        src = os.path.join(out, att["exportedFileName"])
        name = att.get("suggestedHumanReadableName") or att.get("name") or ""
        if not name or not os.path.exists(src):
            continue
        with open(src, "rb") as image:
            is_png = image.read(8) == b"\x89PNG\r\n\x1a\n"
        if not is_png:
            os.remove(src)
            continue
        # The attachment's own name already carries `.png`; appending
        # another produced `01-list.png.png`.
        stem = name[:-4] if name.lower().endswith(".png") else name
        # Recent Xcode exporters append an index and attachment UUID.
        stem = re.sub(r"_\d+_[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$", "", stem, flags=re.I)
        target = os.path.join(out, f"{stem}.png")
        if target != src and os.path.exists(target):
            raise SystemExit(f"duplicate screenshot name: {stem}")
        shutil.move(src, target)
        att["exportedFileName"] = os.path.basename(target)
        screenshots.append(att)
    entry["attachments"] = screenshots
with open(manifest, "w") as dest:
    json.dump(entries, dest, indent=2)
    dest.write("\n")
PY

COUNT=$(find "$exported" -type f -name '*.png' | wc -l | tr -d ' ')
# Zero is a failure, not a result. The first version of this script
# reported success having taken no pictures at all, which is the same
# shape as a gate that cannot come out red.
if [ "$COUNT" -eq 0 ]; then
    echo "!! no shots — did LayoutShotTests skip? it needs TEST_RUNNER_MAILRS_SHOTS=1"
    exit 1
fi
rm -rf "$OUT"
mv "$exported" "$OUT"
echo "==> $COUNT shots — size=$SIZE appearance=$APPEARANCE language=$LANGUAGE — in ios/.shots/"
ls "$OUT"
