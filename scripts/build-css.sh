#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ -x tools/tailwindcss ]]; then
  exec tools/tailwindcss \
    -c tailwind.config.js \
    -i ui/styles/tailwind.css \
    -o ui/styles/app.css \
    --minify
fi

exec npx --yes tailwindcss@3.4.17 \
  -c tailwind.config.js \
  -i ui/styles/tailwind.css \
  -o ui/styles/app.css \
  --minify
