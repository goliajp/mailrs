#!/usr/bin/env bash
# direct-deploy.sh — the default release path (user decision 2026-07-18):
# build locally, publish to ghcr, and roll prod (t02). The CI path
# (v*/web-v* tags) runs only when explicitly requested — it takes ~1.5 h
# vs ~15 min for this script, and every gate that matters runs here:
# fmt+clippy+test and the release perf budgets up front, replay-clean
# and the version probe after the roll.
#
# Usage:
#   ./scripts/direct-deploy.sh <version>            # e.g. 2.9.14
#   SKIP_BUILD=1 ./scripts/direct-deploy.sh <ver>   # reuse last local image
#   SKIP_GATE=1  ./scripts/direct-deploy.sh <ver>   # emergency: skip the gate
#   SKIP_WEB=1   ./scripts/direct-deploy.sh <ver>   # backend-only roll
#   WEB_ONLY=1   ./scripts/direct-deploy.sh <ver>   # web-only roll
#
# Steps:
#   0. gate: fmt + clippy + test + release perf gates. This used to be
#      described here as living "outside CI" and was in practice
#      whatever the person deploying remembered to run. It is now part
#      of the script, because the alternative is that it happens
#      sometimes. clippy and the tests run on a Linux runner
#      (scripts/remote-gate.sh) alongside steps 0-1 here; nothing is
#      published until it passes.
#   1. buildx a linux/arm64 image locally (t02 is arm64)
#   2. push ghcr.io/goliajp/mailrs:<version> (arm64-only; best-effort —
#      a push failure warns but never blocks the deploy)
#   3. prod (t02): save|ssh load, bump MAILRS_VERSION, compose up
#   4. verify prod: :3301 up, health version matches, AOF replay (clean)
#   5. web: build + rsync into the webapi-fc bind mount, then verify the
#      container actually serves the new bundle. Added 2026-07-30 — until
#      then this script shipped only the containers, so every frontend
#      change since 2026-07-08 reached prod with the old bundle serving.
#   6. prune target/: cargo never reclaims superseded artifacts, and a
#      deploy is the moment the churn just happened.
set -euo pipefail

VERSION="${1:?usage: direct-deploy.sh <version>}"
TAG="mailrs:deploy-local"
GHCR="ghcr.io/goliajp/mailrs:$VERSION"
PROD="root@t02.golia.jp"
cd "$(dirname "$0")/.."

source scripts/release-repo.sh
HEAD_AT_START="$(release_head)"
release_require_clean

# The inverse of SKIP_WEB, and the reason it had to exist: the browser
# bundle changes far more often than the binary, and without this the
# only way to ship a frontend fix was a twenty-minute image rebuild that
# produced a byte-identical binary. On 2026-08-05 prod was serving a
# bundle five commits old — including the fix for the bug being reported
# — because that rebuild is enough friction to put the deploy off.
#
# It skips the Rust gate too. Nothing Rust ships, so `cargo test` here
# would only be verifying that the commit prod is already running still
# passes. `bun run check` and the web tests (on a runner) still run, inside step 5.
if [ "${WEB_ONLY:-0}" = 1 ]; then
    echo "==> WEB_ONLY=1 — steps 0-4 and 6 skipped; prod keeps the binary it is running"
    if [ "${SKIP_WEB:-0}" = 1 ]; then
        echo "!! WEB_ONLY=1 and SKIP_WEB=1 together ship nothing"
        exit 1
    fi
    # Not SKIP_GATE: that one prints "shipping unverified code to prod",
    # which would be false here — step 5 still runs check + test.
    WEB_ONLY_SKIPS_RUST_GATE=1
elif ! command -v jq >/dev/null; then
    echo "Install jq to verify the deployed service." >&2
    exit 1
fi

if [ "${SKIP_GATE:-0}" != 1 ] && [ "${WEB_ONLY_SKIPS_RUST_GATE:-0}" != 1 ]; then
    echo "==> [0/6] gate: parity + fmt + clippy + test + perf"

    # webapi and fastcore are two processes talking over the core RPC
    # contract, and the client spells every path again in a `format!` —
    # a typo on either side is a 404 nothing else catches.
    #
    # Neither check compiles anything, so both run first — a break is
    # cheaper to learn about before a ten-minute test run than after.
    ./scripts/check-core-contract.sh
    # The two cores must serve one contract: pg-core ⊆ fastcore hard, and
    # the reverse as a ratchet (that set is the pg-core reactivation debt).
    # Replaces core_rpc/tests/parity.rs, which named both router files by
    # path — both had moved, one to a path that never existed — and only
    # compiled under a feature nothing built, so none of it ever fired.
    ./scripts/check-core-parity.sh

    # A crate in this repo depended on by version alone resolves to the
    # published copy, so both end up in the binary and edits to the local
    # one do nothing. 23 crates were duplicated that way until
    # 2026-08-03, two at different versions. Costs nothing to check.
    ./scripts/check-workspace-deps.sh

    # The same duplication one layer out: `kevy-index` is depended on
    # directly and has to move with `kevy-embedded`. Its manifest has
    # said so since it was written, and on 2026-08-31 the workspace
    # went to 6.2.1 while the pin stayed at 5.4.
    ./scripts/check-kevy-versions.sh

    # cargo audit + cargo deny over Cargo.lock. Here rather than on the
    # runner: both fetch the advisory database and the crates.io index,
    # this machine has them installed, and neither compiles anything.
    ./scripts/check-security.sh

    # A cache with no expiry is a claim that nothing can change what
    # it holds, and two of the three in this tree were false: a thread
    # showed two messages of three through every reload, and a fraud
    # verdict showed the reasons of a rule that had been retired.
    # Not seeing mail is the same class of failure as not receiving it.
    ./scripts/check-forever-caches.sh

    # Nothing verifies a TLS peer against a browser's roots alone.
    # `webpki-roots` tracks Mozilla's browser program and does not ship
    # `DigiCert Global Root CA`, which every Microsoft-hosted domain
    # chains to — so on 2026-08-17 mail to every Microsoft 365 tenant
    # was undeliverable, and the same choice was live in two more
    # places: DANE's PKIX half, and reqwest 0.12's `rustls-tls` in
    # `webapi` (identity providers, unsubscribe endpoints) and
    # `mail-builder`.
    ./scripts/check-tls-trust.sh

    # Every fixture that starts a container takes the shared startup lock
    # and the shared timeout. outbound-queue's took neither, while
    # test-docker's own doc counted it among the six that did — and six
    # of the nine container timeouts that failed two gates on 2026-08-17
    # came from there. A shared fix a caller can silently skip is no fix.
    ./scripts/check-container-fixtures.sh

    # Three checks for one failure mode: a capability that exists on
    # one side of the wire and nowhere on the other, with nothing
    # saying so. Each was written on 2026-08-10 after finding its own
    # instance by reading, and each found more the moment it ran.
    #
    #   dead-routes   — a registered route no client calls. Found
    #                   `POST /api/scheduled/{id}/cancel` with no
    #                   caller anywhere, on the day iOS learned to
    #                   *create* a scheduled send.
    #   inert-fields  — a field written to a thread hash that no reader
    #                   parses. That was `snoozed_until`: snoozing did
    #                   nothing at all, on both clients, for months.
    #   shared-keys   — a shared kevy key spelled instead of imported.
    #                   The sender's due-sweep had drifted to a key
    #                   nothing writes, so no scheduled message ever left.
    ./scripts/check-dead-routes.sh
    ./scripts/check-inert-fields.sh
    ./scripts/check-shared-keys.sh
    # A fourth of the same family: a blocking BRPOP on a runtime worker.
    # A written rule required the wrapper and listed the one
    # call site that lacked it among its compliant callers — so fastcore
    # burned a worker permanently and could not exit on SIGTERM, while the
    # rule said otherwise. Prose cannot tell it has stopped being true.
    ./scripts/check-blocking-pops.sh
    ./scripts/check-client-contracts.sh

    # The 500-line file and 200-line function limits, as ratchets: a new
    # overrun fails, and one already on a baseline may only shrink. 51 files
    # were over with no gate at all, because the file-size rule this repo
    # carried until 2026-08-02 listed *torajs*'s debt table instead.
    ./scripts/check-file-size.sh
    ./scripts/check-fn-size.sh

    cargo fmt --all --check

    # clippy, the dormant-lane checks and the test suite run on a Linux
    # runner, started now and collected before anything is published;
    # remote-gate.sh says why. The perf budgets below and the image build
    # after them share this machine in turn, while the runner works.
    REMOTE_LOG=$(mktemp -t mailrs-remote-gate)
    echo "    remote gate started; log: $REMOTE_LOG.{out,err}"
    # test results apart from cargo's status lines, which split them mid-line
    ./scripts/remote-gate.sh "$HEAD_AT_START" > "$REMOTE_LOG.out" 2> "$REMOTE_LOG.err" &
    REMOTE_PID=$!
    # the runner's lane must not outlive a failure here or in the build
    trap 'kill "$REMOTE_PID" 2>/dev/null || true' EXIT

    # Release-profile budgets, ~23s once target/release is warm; the
    # first run after a clean target/ pays for a full fat-LTO build. They
    # were measured on this machine and fail on the runner's slower cores,
    # so they stay here — and nothing else builds here while they run.
    # Exit 75 means the machine stayed too busy to measure: not a pass,
    # so nothing ships, and not a regression either.
    PERF_RC=0
    ./scripts/perf-gates.sh || PERF_RC=$?
    if [ "$PERF_RC" = 75 ]; then
        echo "!! stopped: machine too busy to judge perf (see the load1 lines above); nothing was published"
        exit 75
    elif [ "$PERF_RC" != 0 ]; then
        exit "$PERF_RC"
    fi
elif [ "${WEB_ONLY_SKIPS_RUST_GATE:-0}" = 1 ]; then
    echo "==> [0/6] Rust gate skipped: WEB_ONLY ships no binary (step 5 runs the web check and tests)"
else
    echo "!! [0/6] SKIP_GATE=1 — shipping unverified code to prod"
fi

if [ "${WEB_ONLY:-0}" = 1 ]; then
    echo "==> [1-4/6] skipped (WEB_ONLY)"
elif [ "${SKIP_BUILD:-0}" != 1 ]; then
    echo "==> [1/6] local arm64 build ($VERSION)"
    # A builder of our own, named here rather than whichever one the machine
    # currently has selected. The shared default builder's cache is evicted
    # by other projects' builds within hours, so the target cache mount in
    # Dockerfile never survived between deploys and every image build ran
    # the release profile from nothing. The GC policy lives in
    # scripts/buildkitd.toml; it applies when the builder is created, so
    # after changing it run `docker buildx rm mailrs-release` once.
    BUILDER=mailrs-release
    docker buildx inspect "$BUILDER" >/dev/null 2>&1 \
        || docker buildx create --name "$BUILDER" --driver docker-container \
            --buildkitd-config scripts/buildkitd.toml >/dev/null
    docker buildx build \
        --builder "$BUILDER" \
        --platform linux/arm64 \
        --build-arg VERSION="$VERSION" \
        --build-arg CACHE_BUST="direct-$VERSION" \
        --build-arg GIT_COMMIT="$HEAD_AT_START" \
        -t "$TAG" \
        --load \
        .
else
    echo "==> [1/6] SKIP_BUILD=1 — reusing local $TAG"
fi

if [ -n "${REMOTE_PID:-}" ]; then
    echo "==> [0/6] waiting for the remote gate"
    REMOTE_RC=0
    wait "$REMOTE_PID" || REMOTE_RC=$?
    trap - EXIT
    if [ "$REMOTE_RC" != 0 ]; then
        echo "!! remote gate failed — nothing was published. Last lines of $REMOTE_LOG.{err,out}:"
        tail -25 "$REMOTE_LOG.err"; tail -25 "$REMOTE_LOG.out"
        exit 1
    fi
    ./scripts/gate-tally.sh "$REMOTE_LOG.out"
    rm -f "$REMOTE_LOG" "$REMOTE_LOG.out" "$REMOTE_LOG.err"
fi

# The gate and the image build take minutes, and `docker buildx build .`
# sends the working directory, not the commit — so a tree edited while
# they ran ships code the gate never saw and no commit records. Checking
# once at the top does not cover that window; this one caught nothing on
# 2026-07-30 only because the deploy was killed by hand.
release_require_clean
head_after_gate="$(release_head)"
if [ "$head_after_gate" != "$HEAD_AT_START" ]; then
    echo "!! HEAD moved during the gate ($HEAD_AT_START -> $head_after_gate)"
    echo "!! the gate verified a different commit than this would ship"
    exit 1
fi

if [ "${WEB_ONLY:-0}" != 1 ]; then
# Pin the local image once. Another build can move the deploy-local tag
# while the remote gate is running.
image_id=$(docker image inspect --format '{{.Id}}' "$TAG")
identity=$(docker image inspect --format '{{.Os}}/{{.Architecture}} {{with .Config.Labels}}{{index . "org.opencontainers.image.version"}} {{index . "org.opencontainers.image.revision"}}{{end}}' "$image_id")
if [ "$identity" != "linux/arm64 $VERSION $HEAD_AT_START" ]; then
    echo "Image $TAG reports '$identity'; expected linux/arm64 $VERSION $HEAD_AT_START. Rebuild before publishing." >&2
    exit 1
fi
echo "==> [2/6] push $GHCR (best-effort)"
docker tag "$image_id" "$GHCR"
GHCR_STATE="ghcr pushed"
if ! docker push "$GHCR"; then
    echo "!! ghcr push failed — continuing with the deploy (image still ships via save|load)"
    GHCR_STATE="ghcr NOT pushed: run docker push $GHCR"
fi

echo "==> [3/6] prod: save | ssh load + compose up"
docker save "$GHCR" | gzip -1 | ssh "$PROD" 'gunzip | docker load'
if [ "${VERIFY_FRAUD_MIGRATION:-0}" = 1 ]; then
    ./scripts/check-fraud-migration.sh "$GHCR"
fi
# Mount the directory, not active.lua itself: rename must be visible to both
# scoring roles. Never overwrite a bundle published independently of binaries.
ssh "$PROD" "set -e
mkdir -p /apps/mailrs/fraud-rules
exec 9>/apps/mailrs/fraud-rules/.publish.lock
flock -x 9
if [ ! -f /apps/mailrs/fraud-rules/active.lua ]; then
  docker run --rm --network none --entrypoint mailrs-fraud-check '$GHCR' bundle > /apps/mailrs/fraud-rules/bootstrap.lua
  chmod 644 /apps/mailrs/fraud-rules/bootstrap.lua
  mv /apps/mailrs/fraud-rules/bootstrap.lua /apps/mailrs/fraud-rules/active.lua
fi"

# Ship the compose file too. Without this a deploy silently keeps the
# host's old one, so any environment change (a new variable, a changed
# default) never reaches the containers while the version number and
# the image both look correct. That is exactly how MAILRS_DKIM_KEYS sat
# unread in .env while every domain signed with the wrong d= — see
# v2.10.0.
#
# The old line here kept a timestamped copy on every deploy, and by
# 2026-08-12 that was 126 files nobody had ever opened. A backup taken
# unconditionally is not a safety net: this file is derived from
# `deploy/docker-compose.prod.yml`, so every one of those copies was a
# worse duplicate of something git already had, and the one case that
# genuinely could not be recovered — someone editing the host copy by
# hand — was buried in the churn.
#
# So the copy is conditional, and it converges: the host file is
# compared against the exact bytes the last deploy wrote, kept beside
# it. Equal means nothing is at risk and nothing is written. Different
# means the host was edited by hand and that edit is about to be
# overwritten — worth a timestamped copy *and* saying so, because the
# person who made it is not necessarily the person deploying.
#
# `.prev` is a single overwritten file for "put it back right now";
# anything older is a git checkout away.
ssh "$PROD" 'cd /apps/mailrs || exit 1
if [ -f docker-compose.yml.deployed ] && ! cmp -s docker-compose.yml docker-compose.yml.deployed; then
    keep="docker-compose.yml.bak-$(date +%Y%m%d-%H%M%S)"
    cp docker-compose.yml "$keep"
    echo "    !! host compose was edited by hand since the last deploy — kept $keep"
    diff docker-compose.yml.deployed docker-compose.yml | head -20 | sed "s/^/       /"
fi
cp docker-compose.yml docker-compose.yml.prev 2>/dev/null || true
# Bound the hand-edit copies too. They should be rare; a runaway here
# would just be the old problem wearing a condition.
ls -t docker-compose.yml.bak-20* 2>/dev/null | tail -n +11 | xargs -r rm -f'
scp -q deploy/docker-compose.prod.yml "$PROD:/apps/mailrs/docker-compose.yml"
# Record what we wrote, so the next deploy can tell our own bytes from
# someone else's edit.
ssh "$PROD" "cd /apps/mailrs && cp docker-compose.yml docker-compose.yml.deployed"

# A maintenance window on the ops daemon for the restarts below: every
# process goes unread for a minute or two while it restarts, and on
# 2026-12-09 that went out as two "Parse failures are rising" mails at a
# value of 0. The window lives in the daemon's own store, so it outlasts
# the daemon's restart in the roll. It is closed once prod is verified;
# a deploy that stops before that leaves it to expire after 30 minutes.
# An ops daemon that does not answer does not stop the deploy, but says so.
OPS_WINDOW="deploy $VERSION ($HEAD_AT_START)"
if ! ssh -n "$PROD" "docker exec mailrs-ops mailrs-ops maintenance start --for 30m --reason '$OPS_WINDOW' --by direct-deploy"; then
    echo "    !! ops maintenance window not opened: restart gaps may be alerted"
fi

# The kevy-server container, which the roll below will not touch.
#
# That roll names four services and passes --no-deps, so `mailrs-kevy`
# keeps running whatever it was started with. Shipping the compose file
# is therefore only half of a kevy upgrade: on 2026-09-07 the file on
# the host said 6.3.0 while the container ran 6.2.2, which is worse than
# either one alone — the next person to run a plain `docker compose up
# -d` would have swapped the engine underneath a live mail server with
# no backup and no warning.
#
# So the tags are compared and acted on, before the four services roll
# rather than after: kevy first means the mailrs processes come up
# against the new engine with fresh pools. The other order leaves
# webapi holding dead connections — measured at ~2 minutes of
# `"kevy":false, "status":"degraded"` on :3103 while the pool evicts
# them one op at a time.
#
# The backup is not optional and not cheap-to-skip prudence: the
# compose file's own comment records that a swap-back stops working
# after the first BGREWRITEAOF, when the older binary calls each shard
# corrupt and comes up with 1 key instead of 33,636. 293 MB and ~10 s.
if [ "${SKIP_KEVY:-0}" = 1 ]; then
    echo "    !! SKIP_KEVY=1 — kevy-server left as it is; the compose file may now disagree with it"
else
    KEVY_WANT=$(awk -F: '/image: ghcr.io\/goliajp\/kevy:/ { print $NF; exit }' deploy/docker-compose.prod.yml)
    KEVY_HAVE=$(ssh "$PROD" "docker inspect -f '{{.Config.Image}}' mailrs-kevy 2>/dev/null" | sed 's/.*://' || true)
    if [ "$KEVY_WANT" = "$KEVY_HAVE" ]; then
        echo "    kevy-server already on $KEVY_WANT"
    else
        echo "==> [3b/6] kevy-server $KEVY_HAVE -> $KEVY_WANT"
        # Read the key count BEFORE the stop: it is the one number that
        # says the new engine recovered what the old one held, and it
        # cannot be taken afterwards.
        KEYS_BEFORE=$(ssh "$PROD" "docker exec mailrs-kevy kevy-cli DBSIZE" 2>/dev/null | tr -dc '0-9')
        echo "    keys before: ${KEYS_BEFORE:-?}"
        ssh "$PROD" "set -e
          docker stop -t 60 mailrs-kevy >/dev/null
          ts=\$(date +%Y%m%d-%H%M)
          cp -a /var/lib/docker/volumes/mailrs_kevy-server-data/_data /apps/mailrs/kevy-backup-\$ts
          echo \"    backup: /apps/mailrs/kevy-backup-\$ts (\$(du -sh /apps/mailrs/kevy-backup-\$ts | cut -f1))\"
          ls -dt /apps/mailrs/kevy-backup-* | tail -n +4 | xargs -r rm -rf
          cd /apps/mailrs && docker compose up -d --no-deps kevy-server >/dev/null 2>&1"

        for i in $(seq 1 45); do
            KEVY_STATUS=$(ssh "$PROD" "docker inspect -f '{{.State.Health.Status}}' mailrs-kevy 2>/dev/null" || true)
            [ "$KEVY_STATUS" = healthy ] && { echo "    kevy-server healthy (attempt $i/45)"; break; }
            [ "$i" = 45 ] && { echo "!! kevy-server never became healthy (last: '$KEVY_STATUS')"; exit 1; }
            sleep 2
        done

        # Every shard, not the last line: each of the four persists
        # independently, so one dirty replay among four clean ones is
        # exactly the case a `tail -1` would miss.
        DIRTY=$(ssh "$PROD" "docker logs mailrs-kevy 2>&1 | grep -c 'replayed' " | tr -dc '0-9')
        CLEAN=$(ssh "$PROD" "docker logs mailrs-kevy 2>&1 | grep -c '(clean)'" | tr -dc '0-9')
        echo "    replay: $CLEAN of $DIRTY shard AOFs clean"
        [ "$DIRTY" = "$CLEAN" ] || echo "!! a shard replay was not clean — AOF black-hole SOP, backup is above"

        KEYS_AFTER=$(ssh "$PROD" "docker exec mailrs-kevy kevy-cli DBSIZE" 2>/dev/null | tr -dc '0-9')
        echo "    keys after:  ${KEYS_AFTER:-?}"
        # Keys may rise (writers kept going) and TTLs may expire, so this
        # is a collapse detector, not an equality check: the 5.x-binary
        # failure it is here to catch left 1 key out of 33,636.
        if [ -n "$KEYS_BEFORE" ] && [ -n "$KEYS_AFTER" ] \
           && [ "$KEYS_AFTER" -lt $(( KEYS_BEFORE / 2 )) ]; then
            echo "!! keys collapsed $KEYS_BEFORE -> $KEYS_AFTER — restore the backup above before anything writes"
            exit 1
        fi
    fi
fi

# Stop fastcore by itself first, and keep what it said on the way out.
#
# `compose up -d` recreates the container, and a recreated container
# takes its logs with it — so the one process whose shutdown decides
# whether the next replay is clean is also the one whose shutdown nobody
# can read afterwards. Three deploys have left a 4-byte torn frame at
# the AOF tail (2026-07-31 twice, 2026-08-16), each quarantined as the
# identical `19 00 00 00` length prefix, and every time the evidence for
# *why* had already been deleted by the thing that caused it.
#
# So: stop it on its own, with room (the flush is measured at 0.65 s, so
# 60 s is not about speed — it is about never being the reason), print
# the last lines, and only then roll. A deploy that tears the tail now
# leaves a record of whether the graceful path ran at all.
ssh "$PROD" "docker stop -t 60 mailrs-fastcore >/dev/null 2>&1 || true
  echo '    fastcore shutdown:'
  docker logs --tail 12 mailrs-fastcore 2>&1 \
    | grep -iE 'SIGTERM|SIGINT|shutdown|exiting|flush' | sed 's/^/      /' \
    || echo '      !! no shutdown lines — the process did not run its handler'"
# The receiver's logs are the only record of SMTP sessions and they go
# with the container. Save them here, right before it is recreated:
# saved at the start of the deploy, the gate's 10-20 minutes in between
# were lost every time. fastcore is already stopped at this point, so a
# failed save is reported and the roll goes on.
ssh "$PROD" "umask 077 && mkdir -p /apps/mailrs/receiver-logs \
  && f=/apps/mailrs/receiver-logs/receiver-\$(date -u +%Y%m%dT%H%M%SZ)-pre-$VERSION.log \
  && docker logs mailrs-receiver >\$f 2>&1 \
  && echo \"    receiver logs saved: \$f (\$(wc -l <\$f) lines)\"" \
  || echo "    !! receiver logs NOT saved — they are lost with this roll"
# fastcore first, and the rest only once it answers: it replays its log for
# about ten seconds on start, and a webapi started beside it answers every
# request that needs the core with 503 for that long. The old webapi keeps
# serving the static pages meanwhile.
ssh "$PROD" "cd /apps/mailrs \
  && sed -i 's/^MAILRS_VERSION=.*/MAILRS_VERSION=$VERSION/' .env \
  && docker compose up -d --pull never --no-deps fastcore"
for i in $(seq 1 90); do
    # `/v1/healthz`, and 200 specifically. This probed `/healthz` — which
    # does not exist and answers 404 — and then accepted any non-000 code
    # as success, so what it really tested was "something is listening".
    # That is enough to catch a crash-looping process, but it reports a
    # broken core as healthy, and it printed `healthz=404` on every deploy
    # for long enough that the number stopped being read.
    CODE=$(ssh "$PROD" "docker exec mailrs-fastcore curl -s -m3 -o /dev/null -w '%{http_code}' http://localhost:3301/v1/healthz" 2>/dev/null || true)
    if [ "$CODE" = 200 ]; then
        echo "    fastcore :3301 healthy (attempt $i/90)"
        break
    fi
    if [ "$i" = 90 ]; then
        echo "!! fastcore /v1/healthz never returned 200 after 90 attempts (last: '$CODE') — investigate"
    fi
    sleep 2
done
ssh "$PROD" "cd /apps/mailrs \
  && docker compose up -d --pull never --no-deps receiver webapi-fc fastcore-sender backup fetch ops"

echo "==> [4/6] verify prod"

# webapi-fc's own router is built at process start, so a bad route takes
# it into a restart loop while every fastcore check above still passes —
# that is exactly what 2.19.0 did. Retry, then fail: this used to print
# the version and continue regardless, so a deploy that left the REST API
# and the web UI down still ended with "done". The web step happened to
# catch it, which means `SKIP_WEB=1` would not have.
runtime_ready=false
for i in $(seq 1 45); do
    if ssh -n "$PROD" 'curl -fsS -m5 localhost:3103/api/health && echo && curl -fsS -m5 localhost:3103/api/readiness' 2>/dev/null |
        jq -es --arg version "$VERSION" --arg commit "$HEAD_AT_START" '
          length == 2 and (.[0] | .version == $version and .commit == $commit and
            .ok == true and .kevy == true and has("pg") and .pg == null) and
          .[1].status == "ready"' >/dev/null; then
        runtime_ready=true
        echo "    webapi-fc reports $VERSION at $HEAD_AT_START with healthy Kevy and a ready core (attempt $i/45)"
        break
    fi
    sleep 2
done
if [ "$runtime_ready" != true ]; then
    echo "!! webapi-fc on :3103 did not report $VERSION at $HEAD_AT_START with healthy Kevy storage and a ready core"
    echo "!! docker logs mailrs-webapi-fc | tail -30   (a route-table panic prints here)"
    ssh "$PROD" "docker ps --format '{{.Names}}\t{{.Status}}' | grep webapi" || true
    exit 1
fi
# Check the user-facing routes once the expected build and core are ready.
./scripts/post-deploy-probe.sh

REPLAY=$(ssh "$PROD" "docker logs mailrs-fastcore 2>&1 | grep -iE 'kevy: AOF .* replayed' | tail -1" || true)
echo "    replay: $REPLAY"
case "$REPLAY" in
    *"(clean)"*) echo "    replay clean ✓" ;;
    *) echo "!! replay line is NOT clean — investigate before walking away (AOF black-hole SOP)" ;;
esac
if ! ssh -n "$PROD" "docker exec mailrs-ops mailrs-ops maintenance end --reason '$OPS_WINDOW verified' --by direct-deploy"; then
    echo "    !! ops maintenance window not closed: it expires 30 minutes after it opened"
fi
fi

echo "==> [5/6] web: build + rsync"
# Until 2026-07-30 this script shipped only the four Rust containers, so a
# release whose value was in the browser reached prod with the old bundle
# still being served: the backend had the endpoints, the UI had no way to
# call them, and both the image tag and the health version read correct.
# Every frontend change since 2026-07-08 sat undeployed for that reason.
#
# The web-v* CI lane still exists and still owns the tagged path; this is
# the same three steps it runs, locally. `/apps/mailrs/web` is
# bind-mounted into webapi-fc as /opt/mailrs/web:ro and ServeDir reads
# from disk per request, so no container restarts.
if [ "${SKIP_WEB:-0}" != 1 ]; then
    # the tests run on a runner, never on this machine
    RUNNER_NAME=mailrs-web-test ./scripts/runner-run.sh \
        sh -c 'cd web && bun install --frozen-lockfile && bun run test -- --run'
    (
        cd web
        bun install --frozen-lockfile
        bun run check
        # Baked into the bundle via vite.config.ts's `__WEB_VERSION__` and
        # shown by the StatusBar. Prefixed so a directly-deployed bundle is
        # distinguishable from a web-v* one at a glance.
        WEB_VERSION="direct-$VERSION" bunx --bun tsc -b
        WEB_VERSION="direct-$VERSION" bunx --bun vite build
    )
    # No `--delete`. Asset filenames carry a content hash, and a browser tab
    # opened before a deploy still asks for the chunk names it was built
    # against. Deleting them breaks every live tab on the first lazy import:
    # `markdown-preview` is its own chunk, so pressing Preview in a reply
    # after a deploy produced "Something went wrong" — four deploys in one
    # hour on 2026-07-30, each one breaking the tab again.
    #
    # Old chunks are small and immutable; the prune below keeps the
    # directory from growing without bound.
    bash scripts/check-web-bundle.sh web/dist
    rsync -az --exclude='/index.html' -e ssh web/dist/ "$PROD:/apps/mailrs/web/"
    # Keep index.html exact: it is the one unhashed file, and a stale copy
    # would serve the previous build's chunk graph to new visitors.
    rsync -az -e ssh web/dist/index.html "$PROD:/apps/mailrs/web/index.html"
    # Retire assets untouched for 30 days. Long enough that no realistic tab
    # is still holding one, short enough that the directory stays small.
    #
    # The count is compared, not just printed. A `--delete` creeping back
    # into the rsync above, or a prune that suddenly matches everything,
    # breaks every tab opened before the deploy on its first lazy import —
    # `markdown-preview` is its own chunk, so pressing Preview in a reply
    # produced "Something went wrong" four times in one hour on 2026-07-30.
    # A printed number nobody compares would not have said so.
    # The check is on this build's own files, not on the count: a prune
    # that retires month-old chunks lowers the count by design, while the
    # failure it guards against is a live chunk going missing.
    PRUNED=$(ssh -n "$PROD" "find /apps/mailrs/web/assets -type f -mtime +30 -print -delete 2>/dev/null | wc -l | tr -d ' '" || echo 0)
    MISSING=$(ls web/dist/assets | ssh "$PROD" "cd /apps/mailrs/web/assets && while read -r f; do [ -e \"\$f\" ] || echo \"\$f\"; done")
    echo "    retired $PRUNED asset(s) older than 30 days"
    if [ -n "$MISSING" ]; then
        echo "!! this build's assets are missing on prod after the prune:"
        echo "$MISSING" | sed 's/^/!!   /'
        echo "!! check for --delete on the rsync; tabs and new visitors will"
        echo "!! break on their next lazy import"
        exit 1
    fi

    bash scripts/check-web-bundle.sh web/dist ssh "$PROD"
    bash scripts/check-web-bundle.sh web/dist --public-url https://mail.golia.ai
else
    echo "!! [5/6] SKIP_WEB=1 — prod keeps the bundle it already has"
fi

if [ "${WEB_ONLY:-0}" = 1 ]; then
    echo "==> [6/6] skipped (WEB_ONLY) — no cargo build ran, nothing to reclaim"
else
    echo "==> [6/6] prune target/"
    # Keep recent build artifacts warm for the next deploy.
    ./scripts/prune-target.sh
    # Verify the listeners advertised to mail clients through public DNS.
    python3 deploy/self-host/check-mail-ports.py mail.golia.ai --check-pop3 --check-https
fi

if [ "${WEB_ONLY:-0}" = 1 ]; then
    bash scripts/check-hosted-health.sh
else
    bash scripts/check-hosted-health.sh "$VERSION" "$HEAD_AT_START"
fi
bash scripts/check-hosted-discovery.sh

if [ "${WEB_ONLY:-0}" = 1 ]; then
    echo "done: prod web now serving direct-$VERSION; binary untouched"
else
    echo "done: prod on $VERSION (${GHCR_STATE:-ghcr not pushed: web only})"
fi
