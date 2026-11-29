#!/usr/bin/env bash
# release-tag.sh — cut a release tag from develop and push it, which starts
# the workflow for that kind of tag:
#
#   v<X.Y.Z>                 release.yml (gate + multi-arch image + t02
#                            deploy + GitHub Release)
#   v<X.Y.Z>-rc.<n>          release.yml (test downloadable kit and publish a prerelease)
#   web-v<YYYY.MM.DD>-<n>    release-web.yml (bun check + test, build
#                            web/dist, rsync it to t02; no restart)
#
# Usage: ./scripts/release-tag.sh v2.9.31
#        ./scripts/release-tag.sh web-v2026.10.18-1
#        ./scripts/release-tag.sh v2.9.31 --dry-run   # print, touch nothing
#
# The everyday release is ./scripts/direct-deploy.sh; this lane is for
# when a multi-arch image and a GitHub Release are wanted.
#
# release.yml's own `gate` job (full test suite) is what stands between
# the tag and production.
#
# Pushing a tag starts a deploy pipeline, so it asks first, and
# --dry-run exists to see what it would do.
set -euo pipefail

if (( $# < 1 || $# > 2 )); then
    echo "Usage: release-tag.sh TAG [--dry-run]" >&2
    exit 2
fi
TAG=$1
option=${2-}
if (( $# == 2 )) && [[ $option != --dry-run ]]; then
    echo "Unknown release option: $option (expected --dry-run)" >&2
    exit 2
fi
cd "$(dirname "$0")/.."

candidate=0
if [[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    WORKFLOW=release.yml
elif [[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+-rc\.(0|[1-9][0-9]*)$ ]]; then
    WORKFLOW=release.yml
    candidate=1
elif [[ "$TAG" =~ ^web-v[0-9]{4}\.[0-9]{2}\.[0-9]{2}-[0-9]+$ ]]; then
    WORKFLOW=release-web.yml
else
    echo "!! tag must look like v1.2.3, v1.2.3-rc.1 or web-v2026.10.18-1 (got '$TAG')"
    exit 1
fi

if [[ $WORKFLOW == release.yml ]]; then
    pg_tag="${TAG#v}-pg"
    if (( ${#pg_tag} > 128 )); then
        echo "Release version exceeds the image tag limit with the PostgreSQL -pg suffix." >&2
        exit 1
    fi
fi

source scripts/release-repo.sh
if [[ $RELEASE_VCS == alt ]]; then
    branch=$(alt status --json | jq -er .branch)
else
    branch=$(git branch --show-current)
fi
if [[ $branch != develop ]]; then
    echo "!! release from develop (on '$branch')"
    exit 1
fi
release_require_clean

release_commit=$(release_head)
existing_tag=0
if tag_object=$("$RELEASE_VCS" rev-parse "refs/tags/$TAG" 2>/dev/null); then
    if (( ! candidate )) || [[ $("$RELEASE_VCS" cat-file -t "$tag_object") != tag ]] ||
        [[ $("$RELEASE_VCS" cat-file -p "$tag_object" | sed -n '1p') != "object $release_commit" ]]; then
        echo "!! tag $TAG already exists locally"
        exit 1
    fi
    existing_tag=1
fi

echo "==> $TAG from develop @ ${release_commit:0:12} — starts $WORKFLOW"

if [[ $option == --dry-run ]]; then
    if (( candidate )); then
        echo "==> dry run — would tag $release_commit and push only refs/tags/$TAG"
    else
        echo "==> dry run — would finish $TAG with $RELEASE_VCS flow and push the release"
    fi
    exit 0
fi

if [[ $RELEASE_VCS == alt && -z ${GH_REPO:-} ]]; then
    origin=$(alt remote list --json | jq -er '.remotes[] | select(.name == "origin") | .url')
    GH_REPO=$(python3 -c 'from urllib.parse import urlsplit
import sys
u = urlsplit(sys.stdin.read().strip())
if not u.hostname or not u.path.strip("/"):
    sys.exit("Set GH_REPO to the GitHub repository for this release")
print(u.hostname + "/" + u.path.strip("/").removesuffix(".git"))' <<< "$origin")
    export GH_REPO
fi

# Two releases racing each other would deploy t02 twice, in an order
# nobody chose.
LIVE="$(gh run list --workflow "$WORKFLOW" --limit 20 --json headBranch,status \
    --jq '[.[] | select(.status=="in_progress" or .status=="queued")] | .[0].headBranch')"
if [ -n "$LIVE" ] && [ "$LIVE" != "null" ]; then
    echo "!! $WORKFLOW is still running for $LIVE — wait for it or cancel it first"
    exit 1
fi

printf '==> about to tag %s and push (starts %s). Continue? [y/N] ' "$TAG" "$WORKFLOW"
read -r reply </dev/tty
case "$reply" in
    y | Y) ;;
    *) echo "aborted"; exit 1 ;;
esac

if (( candidate )); then
    if (( ! existing_tag )); then
        "$RELEASE_VCS" tag -a -m "Release candidate $TAG" "$TAG" "$release_commit"
    fi
    "$RELEASE_VCS" push origin "refs/tags/$TAG"
    echo "Pushed $TAG for installation tests and prerelease publication."
    exit 0
fi

echo "==> [1/2] $RELEASE_VCS flow release $TAG"
if [[ $RELEASE_VCS == alt ]]; then
    alt flow release start "$TAG"
    alt flow release finish "$TAG"
    alt tag -a -m "Release $TAG" "$TAG" master
else
    git flow release start "$TAG" >/dev/null
    GIT_MERGE_AUTOEDIT=no git flow release finish -m "Release $TAG" "$TAG" >/dev/null
    git checkout -q develop
fi

echo "==> [2/2] push — this starts $WORKFLOW"
if [[ $RELEASE_VCS == alt ]]; then
    alt push origin refs/heads/master refs/heads/develop "refs/tags/$TAG"
else
    git push origin master develop "refs/tags/$TAG"
fi

echo "Pushed $TAG. Follow $WORKFLOW in the repository's GitHub Actions runs."
