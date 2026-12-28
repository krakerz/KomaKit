#!/usr/bin/env bash
set -euo pipefail

# Installs KomaKit Desktop from an unpacked release bundle into ~/.local.
# Safe to re-run for upgrades while the app is running (copy-then-rename).

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
app_id="rie_zel.komakit.desktop"
app_dir="$data_home/komakit-desktop"
bin_dir="$HOME/.local/bin"
apps_dir="$data_home/applications"
icons_dir="$data_home/icons/hicolor/scalable/apps"

if [ ! -f "$script_dir/komakit-gtk" ]; then
  echo "error: komakit-gtk not found in $script_dir (run from the unpacked release folder)" >&2
  exit 1
fi
if [ ! -d "$script_dir/desktop-core-sidecar" ]; then
  echo "error: desktop-core-sidecar directory not found in $script_dir (run from the unpacked release folder)" >&2
  exit 1
fi

mkdir -p "$app_dir" "$bin_dir" "$apps_dir" "$icons_dir"

install -m 755 "$script_dir/komakit-gtk" "$app_dir/.komakit-gtk.new"
mv -f "$app_dir/.komakit-gtk.new" "$app_dir/komakit-gtk"

# Replace desktop-core-sidecar wholesale so no stale files from older versions stay.
if [ "$script_dir" != "$app_dir" ]; then
  rm -rf "$app_dir/.desktop-core-sidecar.new" "$app_dir/.desktop-core-sidecar.old"
  cp -a "$script_dir/desktop-core-sidecar" "$app_dir/.desktop-core-sidecar.new"
  if [ -d "$app_dir/desktop-core-sidecar" ]; then
    mv "$app_dir/desktop-core-sidecar" "$app_dir/.desktop-core-sidecar.old"
  fi
  mv "$app_dir/.desktop-core-sidecar.new" "$app_dir/desktop-core-sidecar"
  rm -rf "$app_dir/.desktop-core-sidecar.old"

  for extra in uninstall.sh INSTALL.txt LICENSE "$app_id.desktop" "$app_id.svg"; do
    if [ -f "$script_dir/$extra" ]; then
      cp -f "$script_dir/$extra" "$app_dir/$extra"
    fi
  done
fi
[ -f "$app_dir/uninstall.sh" ] && chmod 755 "$app_dir/uninstall.sh"

ln -sfn "$app_dir/komakit-gtk" "$bin_dir/komakit-desktop"
ln -sfn "$app_dir/komakit-gtk" "$bin_dir/komakit-gtk"

if [ -f "$script_dir/$app_id.svg" ]; then
  install -m 644 "$script_dir/$app_id.svg" "$icons_dir/$app_id.svg"
fi

# Absolute Exec/Icon: desktop launchers and Steam don't reliably include ~/.local/bin in PATH.
if [ -f "$script_dir/$app_id.desktop" ]; then
  sed \
    -e "s|^Exec=.*|Exec=$app_dir/komakit-gtk|" \
    -e "s|^Icon=.*|Icon=$icons_dir/$app_id.svg|" \
    "$script_dir/$app_id.desktop" > "$apps_dir/.$app_id.desktop.new"
  chmod 644 "$apps_dir/.$app_id.desktop.new"
  mv -f "$apps_dir/.$app_id.desktop.new" "$apps_dir/$app_id.desktop"
fi

command -v update-desktop-database >/dev/null 2>&1 &&
  update-desktop-database "$apps_dir" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 &&
  gtk-update-icon-cache -f -t "$data_home/icons/hicolor" 2>/dev/null || true

echo "Installed KomaKit Desktop to $app_dir"
echo "Run: komakit-desktop (or launch KomaKit from your app menu)"
if [[ ":$PATH:" != *":$bin_dir:"* ]]; then
  echo "Note: $bin_dir is not in your PATH; the app menu entry works regardless."
fi
echo "Updates: Settings -> App Updates"
echo "Uninstall: $app_dir/uninstall.sh (keeps ~/.komakit-desktop data)"
