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
