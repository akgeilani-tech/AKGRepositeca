#!/bin/sh
# Limpieza de integración de usuario al desinstalar AKG Repositeca.
# No toca bibliotecas, bases de datos de bibliotecas ni el token del llavero.

set -e

for home in /home/* /root; do
  [ -d "$home" ] || continue
  user="$(basename "$home")"

  if getent passwd "$user" >/dev/null 2>&1; then
    if [ -f "$home/.config/systemd/user/akg-repositeca-sync.timer" ]; then
      runuser -u "$user" -- systemctl --user disable --now akg-repositeca-sync.timer >/dev/null 2>&1 || true
    fi
  fi

  rm -f "$home/.config/systemd/user/akg-repositeca-sync.service" \
        "$home/.config/systemd/user/akg-repositeca-sync.timer"

  if getent passwd "$user" >/dev/null 2>&1; then
    runuser -u "$user" -- systemctl --user daemon-reload >/dev/null 2>&1 || true
  fi

  rm -f "$home/.local/bin/akg-repositeca"
  rm -f "$home/.config/com.akgeilani.repositeca/active-library"
  rm -f "$home/.local/share/applications/akg-repositeca.desktop"
  rm -rf "$home/.cache/com.akgeilani.repositeca"

  # No se elimina $home/.local/share/com.akgeilani.repositeca:
  # puede contener una base de datos de una biblioteca antigua.
done

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi

exit 0
