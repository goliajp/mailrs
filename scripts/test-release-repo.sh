#!/usr/bin/env bash
# Verify release preflight and archive contents from equivalent Git and alt checkouts.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
lab=$(mktemp -d)
cleanup() {
    if [[ -e "$lab/workspace/.alt" ]]; then
        (cd "$lab/alt" && alt workspace remove release-check) || return 1
    fi
    rm -rf -- "$lab"
}
trap cleanup EXIT
git init -qb master "$lab/git"
cd "$lab/git"
git config user.name 'Release Test'
git config user.email release@example.test
mkdir scripts
cp "$root"/scripts/release-{repo,tag}.sh scripts/
echo original > document
ln -s document link
git add .
git commit -qm initial
git switch -qc develop
alt import "$lab/alt"
commit=$(git rev-parse HEAD)

for tree in git alt; do
    cd "$lab/$tree"
    source scripts/release-repo.sh
    [[ $(release_head) == "$commit" ]]
    release_require_clean
    bash scripts/release-tag.sh v1.0.0 --dry-run
    if bash scripts/release-tag.sh v1.0.0 --dry-run unexpected; then
        echo 'Release accepted trailing arguments' >&2
        exit 1
    fi
    # Argument validation happens before any repository or network command.
    result=0
    PATH="$lab/empty-path" "$BASH" scripts/release-tag.sh v1.0.0 --dryrun || result=$?
    [[ $result == 2 ]]
    printf -v longest_tag 'v1.0.%0121d' 1
    bash scripts/release-tag.sh "$longest_tag" --dry-run
    if bash scripts/release-tag.sh "${longest_tag}0" --dry-run; then exit 1; fi
    bash scripts/release-tag.sh v1.0.0-rc.1 --dry-run
    if bash scripts/release-tag.sh v1.0.0-rc.01 --dry-run; then exit 1; fi
    "$RELEASE_VCS" config user.name 'Release Test'
    "$RELEASE_VCS" config user.email release@example.test
    "$RELEASE_VCS" tag -a -m 'Release candidate' v1.0.0-rc.1 "$commit"
    bash scripts/release-tag.sh v1.0.0-rc.1 --dry-run
    "$RELEASE_VCS" tag v1.0.0-rc.2 "$commit"
    if bash scripts/release-tag.sh v1.0.0-rc.2 --dry-run; then exit 1; fi
    echo staged > document
    "$RELEASE_VCS" add document
    echo unstaged > document
    echo private > untracked
    if release_require_clean; then echo 'Dirty tree passed preflight' >&2; exit 1; fi
    release_read_tree archive "$commit" > "$lab/$tree.tar"
    mkdir "$lab/$tree-out"
    tar -xf "$lab/$tree.tar" -C "$lab/$tree-out"
    [[ $(cat "$lab/$tree-out/document") == original && ! -e "$lab/$tree-out/untracked" ]]
    [[ -L "$lab/$tree-out/link" && -x "$lab/$tree-out/scripts/release-tag.sh" ]]
done
cmp "$lab/git.tar" "$lab/alt.tar"
cd "$lab/alt"
alt workspace add release-check "$lab/workspace"
cd "$lab/workspace"
source scripts/release-repo.sh
release_require_clean
echo parallel > document
alt add document
alt commit -m 'Workspace-only change'
workspace_commit=$(release_head)
[[ $workspace_commit != "$commit" ]]
[[ $(release_read_tree show HEAD:document) == parallel ]]
[[ $(release_read_tree rev-list --count HEAD) == 2 ]]
echo 'Git and alt both archived the committed tree and refused a dirty release.'
