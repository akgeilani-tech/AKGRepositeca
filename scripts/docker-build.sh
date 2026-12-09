#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

docker build -t akg-repositeca-build -f tools/docker/Dockerfile .

docker run --rm \
  -u "$(id -u):$(id -g)" \
  -e HOME=/home/akram \
  -e XDG_CACHE_HOME=/tmp/akg-cache \
  -e XDG_DATA_HOME=/tmp/akg-data \
  -v "$PWD":/work \
  -v "$HOME/.cargo":/home/akram/.cargo \
  -v "$HOME/.rustup":/home/akram/.rustup \
  -w /work/src-tauri \
  akg-repositeca-build \
  bash -lc '
    cd /work
    if [ -x /work/tools/tailwindcss ]; then
      /work/tools/tailwindcss -c tailwind.config.js -i ui/styles/tailwind.css -o ui/styles/app.css --minify
    else
      npx --yes tailwindcss@3.4.17 -c tailwind.config.js -i ui/styles/tailwind.css -o ui/styles/app.css --minify
    fi
    cd /work/src-tauri
    cargo tauri build --target x86_64-unknown-linux-gnu --bundles deb,rpm,appimage
  '
