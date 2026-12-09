#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
exec cargo tauri build \
  --target x86_64-unknown-linux-gnu \
  --bundles deb,rpm,appimage
