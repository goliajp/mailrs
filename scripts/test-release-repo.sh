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

# Run the stable entry point in the disposable native repository. Only the
# hosting checks and remote push are replaced; flow and tagging use real alt.
mkdir "$lab/bin"
export RELEASE_TEST_ALT
RELEASE_TEST_ALT=$(command -v alt)
cat > "$lab/bin/alt" <<'SH'
#!/bin/sh
if [ "$1" = push ]; then
    [ "$*" = "push origin refs/heads/master refs/heads/develop refs/tags/v1.0.0" ] || exit 1
    touch "$RELEASE_TEST_PUSH"
    exit 0
fi
exec "$RELEASE_TEST_ALT" "$@"
SH
cat > "$lab/bin/gh" <<'SH'
#!/bin/sh
[ "$1 $2" = 'run list' ]
SH
chmod +x "$lab/bin/alt" "$lab/bin/gh"
# A fresh copy leaves the dirty-state and parallel-workspace tests independent.
cd "$lab/git"
git clone -q --no-local . "$lab/stable-git"
cd "$lab/stable-git"
git branch master origin/master
alt import "$lab/stable"
cd "$lab/stable"
alt config user.name 'Release Test'
alt config user.email release@example.test
export RELEASE_TEST_PUSH="$lab/pushed"
PATH="$lab/bin:$PATH" GH_REPO=example.invalid/release/test python3 - <<'PYTHON'
import os
import pty

pid, fd = pty.fork()
if pid == 0:
    os.execlp("bash", "bash", "scripts/release-tag.sh", "v1.0.0")
output = bytearray()
answered = False
while True:
    try:
        chunk = os.read(fd, 4096)
    except OSError as error:
        import errno
        if error.errno != errno.EIO:
            raise
        break
    if not chunk:
        break
    output.extend(chunk)
    if not answered and b"Continue? [y/N]" in output:
        os.write(fd, b"y\n")
        answered = True
_, status = os.waitpid(pid, 0)
if not answered or os.waitstatus_to_exitcode(status) != 0:
    raise SystemExit(output.decode(errors="replace"))
PYTHON
[[ -f "$RELEASE_TEST_PUSH" ]]
[[ $(alt cat-file -t refs/tags/v1.0.0) == tag ]]
[[ $(alt rev-parse 'v1.0.0^{commit}') == "$(alt rev-parse master)" ]]
[[ $(alt cat-file -p refs/tags/v1.0.0 | tail -1) == 'Release v1.0.0' ]]
echo 'Native stable release created the annotated master tag and reached push.'
