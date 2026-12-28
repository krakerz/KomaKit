#!/usr/bin/env bash
set -euo pipefail

# Removes the files, symlinks, desktop entry, and icon installed by install.sh.
# Keeps ~/.komakit-desktop (library, history, downloads, extensions, plugins, logs) intact.

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
app_id="rie_zel.komakit.desktop"
app_dir="$data_home/komakit-desktop"
bin_dir="$HOME/.local/bin"
apps_dir="$data_home/applications"
icons_dir="$data_home/icons/hicolor/scalable/apps"

rm -f "$bin_dir/komakit-desktop" "$bin_dir/komakit-gtk"
rm -f "$apps_dir/$app_id.desktop"
rm -f "$icons_dir/$app_id.svg"
rm -rf "$app_dir"

command -v update-desktop-database >/dev/null 2>&1 &&
  update-desktop-database "$apps_dir" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 &&
  gtk-update-icon-cache -f -t "$data_home/icons/hicolor" 2>/dev/null || true

echo "Uninstalled KomaKit Desktop."
echo "Your data in ~/.komakit-desktop (library, history, downloads, extensions, plugins, logs) was kept intact."
