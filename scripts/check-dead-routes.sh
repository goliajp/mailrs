#!/usr/bin/env bash
# check-dead-routes.sh — every registered route has a caller, or a reason.
#
# The class this catches: a capability that exists on one side of the
# wire and nowhere on the other, with nothing saying so. Found by hand
# on 2026-08-10 — `POST /api/scheduled/{id}/cancel` had no caller in
# either client on the same day iOS learned to *create* a scheduled
# send, and the signature store had three live routes and no client at
# all while the web kept its signature in localStorage.
#
# A route with no client is not automatically wrong. It is wrong when
# nobody has said why, which is what the allow-file is for.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

ALLOW=scripts/dead-routes-allowed.txt

python3 - "$ALLOW" <<'PYEOF'
import glob
import re
import sys

allow_path = sys.argv[1]


def norm(p: str) -> str:
    """Collapse every path parameter to `{}` so a caller that
    interpolates an id matches the route that declares one."""
    p = re.sub(r"\{[^}]*\}", "{}", p.strip().rstrip("/"))
    # A caller writes the value, not the parameter name: an id, a
    # fixture's `thread-1`, an encoded Message-ID.
    p = re.sub(r"/(\d+|<[^>]*>|t\d+|thread[-%][^/]*)(?=/|$)", "/{}", p)
    return p


routes = set()
for path in glob.glob("crates/webapi/src/router/*.rs"):
    for m in re.finditer(r'"(/api/[^"]*)"', open(path).read()):
        routes.add(norm(m.group(1)))

# Callers. The web's `wireFetch` takes paths without the `/api`
# prefix and adds it, so both spellings count.
#
# `types.openapi.ts` is EXCLUDED, and that exclusion is the whole gate.
# It is generated from `web/public/openapi.json`, so every documented
# path appears in it as a string literal — 134 of 168 registered routes
# on 2026-09-02. The spec was counting as a client, so for four routes
# in five this check could not come out non-zero whatever any client
# did. Removing it surfaced 26 routes in one go, listed in the allow
# file under the dated backlog heading.
GENERATED = {"web/src/lib/types.openapi.ts"}
called = set()
web = [f for ext in ("ts", "tsx") for f in glob.glob(f"web/src/**/*.{ext}", recursive=True)]
web = [f for f in web if f.replace("\\", "/") not in GENERATED]
# the Android app is a client too: a route only it calls is not dead
android = glob.glob("android/app/src/main/**/*.kt", recursive=True)
for path in web + glob.glob("ios/Mailrs/**/*.swift", recursive=True) + android:
    text = open(path).read()
    # Interpolations collapse *before* the scan, not after: a TS
    # `${encodeURIComponent(key)}` carries brackets that no path
    # character class contains, so a literal holding one was invisible
    # and its route looked dead. `/api/auth/external/${...}` is
    # reached from an `href`, and this is how it was being missed.
    text = re.sub(r"\$\{[^{}]*(?:\{[^{}]*\}[^{}]*)*\}", "{}", text)
    text = re.sub(r"\\\([^()]*(?:\([^()]*\)[^()]*)*\)", "{}", text)
    # Paths built with `+`: `base + '/start'` after `const base =
    # '/management/passkeys'`, or `"/api/admin/accounts/" + enc(a) +
    # "/quota"`. A file-level constant goes back in place first, then
    # adjacent literals join, and a literal ending in `/` takes the
    # expression after it as a path parameter.
    for name, q, value in re.findall(
        r"(?:const|val|let)\s+([A-Za-z_]\w*)\s*=\s*(['\"`])(/[^'\"`\n]*)\2", text
    ):
        use = r"(?<![\w.])" + name + r"(?=\s*\+)|(?<=\+ )" + name + r"\b|(?<=path: )" + name + r"\b"
        text = re.sub(use, q + value + q, text)
    joined = None
    while joined != text:
        joined = text
        text = re.sub(r"(['\"`])([^'\"`\n]*)\1\s*\+\s*(['\"`])([^'\"`\n]*)\3", r"\1\2\4\1", text)
        text = re.sub(
            r"(['\"`])([^'\"`\n]*/)\1\s*\+\s*[A-Za-z_][\w.!]*(?:\([^()]*\))?",
            r"\1\2{}\1",
            text,
        )
    # A path may be followed by its query string inside the same
    # literal — `path: `/contacts?q=${q}&limit=${n}``. `?` is not a
    # path character, so a regex anchored on the closing quote saw
    # none of those: 19 paths across the tree were invisible, and a
    # route reached only that way looked dead. Terminate on `?` too.
    # A path need not fill the whole literal. `html-frame.tsx` builds
    # `${before}/api/proxy/link?url=${...}` — after the collapse above
    # that reads `{}/api/proxy/link?url={}`, so a pattern anchored on
    # the quotes saw the route and called it dead. Accept a collapsed
    # interpolation as a boundary on either side; the quote anchor is
    # still what keeps a route named in a comment from counting.
    for m in re.finditer(
        r"""(?:['"`]|\{\})(/(?:api/)?[a-zA-Z0-9/_{}$.:%-]*)(?:\?[^'"`]*)?(?:['"`]|\{\})""",
        text,
    ):
        raw = m.group(1)
        if not raw.startswith("/api"):
            raw = "/api" + raw
        called.add(norm(raw.split("?")[0]))
    # Paths built a segment at a time: `.../\(verb)` in Swift,
    # `${id}/star` in TS. Capture the literal suffix so a dynamically
    # assembled route still counts as called.
    for m in re.finditer(r"""/\{\}/([a-z][a-z0-9-]*)""", text):
        called.add(m.group(1))

allowed = {}
for line in open(allow_path):
    line = line.strip()
    if not line or line.startswith("#"):
        continue
    route, _, reason = line.partition("#")
    allowed[norm(route.strip())] = reason.strip()

dead = []
for route in sorted(routes):
    if route in called or route in allowed:
        continue
    # A route whose last segment is named by some client counts: that
    # is the dynamically built form above.
    if route.rsplit("/", 1)[-1] in called:
        continue
    dead.append(route)

stale = sorted(r for r in allowed if r not in routes)

# The other direction: a path the web client's API layer asks for that no
# route serves. `/api/admin/flow` shipped that way once — the client was
# written, the route line never landed — and the page answered 404.
missing = []
for path in glob.glob("web/src/wire/endpoints/*.ts"):
    text = re.sub(r"\$\{[^{}]*(?:\{[^{}]*\}[^{}]*)*\}", "{}", open(path).read())
    for m in re.finditer(r"""path:\s*[`'"](/[^`'"?]*)""", text):
        # a query string appended by a helper collapses to a trailing `{}`
        asked = norm("/api" + re.sub(r"(?<=[^/])\{\}$", "", m.group(1)))
        if asked not in routes:
            missing.append(f"{asked}  ({path})")

if dead:
    print("!! registered, but no client calls them and no reason is given:")
    for route in dead:
        print(f"   {route}")
    print(f"\n   Either wire a client, delete the route, or add it to {allow_path}")
    print("   with a reason after a `#`.")
if stale:
    print(f"!! {allow_path} names routes that no longer exist:")
    for route in stale:
        print(f"   {route}")

if missing:
    print("!! the web client asks for paths no route serves:")
    for m in sorted(set(missing)):
        print(f"   {m}")

if dead or stale or missing:
    sys.exit(1)
print(f"routes: {len(routes)} registered, {len(allowed)} allowed without a client")
PYEOF
