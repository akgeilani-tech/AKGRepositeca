#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

RUNTIME_VERSION="51"
APP_ID="com.akgeilani.repositeca"
BIN="src-tauri/target/x86_64-unknown-linux-gnu/release/akg-repositeca"
DEB="src-tauri/target/x86_64-unknown-linux-gnu/release/bundle/deb/AKG Repositeca_1.1.6_amd64.deb"
STAGING="flatpak/staging"
BUILD_DIR="flatpak/build-dir"
REPO_DIR="flatpak/repo"
OUT="flatpak/AKG-Repositeca-1.1.6-x86_64.flatpak"

if [[ ! -x "$BIN" ]]; then
  echo "Falta el binario release. Ejecuta scripts/build.sh o scripts/docker-build.sh." >&2
  exit 1
fi
if [[ ! -f "$DEB" ]]; then
  echo "Falta el .deb para extraer el plugin GStreamer. Ejecuta scripts/build.sh." >&2
  exit 1
fi

flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y --noninteractive flathub \
  "org.gnome.Platform//${RUNTIME_VERSION}" \
  "org.gnome.Sdk//${RUNTIME_VERSION}"

rm -rf "$STAGING"
mkdir -p "$STAGING/icons" "$STAGING/deb"
cp "$BIN" "$STAGING/akg-repositeca"
cp flatpak/com.akgeilani.repositeca.desktop "$STAGING/"
cp flatpak/com.akgeilani.repositeca.metainfo.xml "$STAGING/"
cp src-tauri/icons/128x128.png "$STAGING/icons/128x128.png"
cp "src-tauri/icons/128x128@2x.png" "$STAGING/icons/128x128@2x.png"
dpkg-deb -x "$DEB" "$STAGING/deb"
cp "$STAGING/deb/usr/lib/AKG Repositeca/gstreamer-1.0/libgsttauriasset.so" "$STAGING/libgsttauriasset.so"
rm -rf "$STAGING/deb"

rm -rf "$BUILD_DIR" "$REPO_DIR"
flatpak-builder --user --force-clean --disable-rofiles-fuse --repo="$REPO_DIR" "$BUILD_DIR" flatpak/com.akgeilani.repositeca.yml
flatpak build-bundle "$REPO_DIR" "$OUT" "$APP_ID"
echo "Flatpak generado: $OUT"
