# shellcheck shell=bash
# Source from the repository root. Native alt workspaces have a .alt file.
if [[ -e .alt && ! -e .git ]]; then
    RELEASE_VCS=alt
else
    RELEASE_VCS=git
fi

release_head() {
    "$RELEASE_VCS" rev-parse HEAD
}

release_require_clean() {
    local status
    if [[ $RELEASE_VCS == alt ]]; then
        status=$(alt status --json) || return 1
        if jq -e '.clean == true and .operation == null' <<< "$status" >/dev/null; then return 0; fi
        alt status >&2
    else
        status=$(git status --porcelain) || return 1
        if [[ -z $status ]]; then return 0; fi
        printf '%s\n' "$status" >&2
    fi
    echo "Release requires a clean working tree." >&2
    return 1
}

# Git's archive and tree readers also handle attributes, symlinks and file modes
# for alt snapshots. Export into a private temporary directory outside the repo.
release_read_tree() (
    if [[ $RELEASE_VCS == git ]]; then
        exec git "$@"
    fi
    local scratch
    scratch=$(mktemp -d) || exit 1
    trap 'rm -rf -- "$scratch"' EXIT
    alt export "$scratch" >&2 || exit 1
    git --git-dir="$scratch/.git" "$@"
)
