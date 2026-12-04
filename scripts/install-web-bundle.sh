#!/usr/bin/env bash
# Keep chunks used by open tabs and switch the entry page after copying its assets.
set -euo pipefail
dist=${1:?supply the built web directory}
dest=${2:?supply the web deployment directory}
bash "$(dirname "$0")/check-web-bundle.sh" "$dist"
for worker in sw.js push-sw.js; do
    if [[ ! -s "$dist/$worker" ]]; then
        echo "Web release is missing $worker" >&2
        exit 1
    fi
done
rsync -az --checksum "$dist/assets/" "$dest/assets/"
rsync -az --checksum --delete-after --exclude=/assets/ --exclude=/index.html "$dist/" "$dest/"
rsync -az --checksum "$dist/index.html" "$dest/index.html"
