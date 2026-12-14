#!/usr/bin/env bash
set -euo pipefail

if [[ "$(uname -s)" != "Linux" ]]; then
    echo "Error: Linux is required to build deb and AppImage packages." >&2
    exit 1
fi

project_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$project_root"

if [[ ! -x node_modules/.bin/tauri ]]; then
    echo "Error: JavaScript dependencies are missing. Run 'npm ci' first." >&2
    exit 1
fi

npm run tauri:build -- --bundles deb,appimage --ci

DEB_DIR="src-tauri/target/release/bundle/deb"

for deb in "$DEB_DIR"/*.deb; do
    [[ -f "$deb" ]] || continue

    version="$(dpkg-deb -f "$deb" Version)"
    arch="$(dpkg-deb -f "$deb" Architecture)"

    tmp_dir="$(mktemp -d)"
    dpkg-deb -R "$deb" "$tmp_dir"

    sed -i \
        -e 's/^Package: fire-mix$/Package: firemix/' \
        -e '/^Package: firemix$/a Provides: fire-mix\nReplaces: fire-mix\nConflicts: fire-mix' \
        "$tmp_dir/DEBIAN/control"

    new_deb="$DEB_DIR/firemix_${version}_${arch}.deb"

    dpkg-deb --build "$tmp_dir" "$new_deb"

    rm -rf "$tmp_dir" "$deb"

    echo "Created: $new_deb"
done