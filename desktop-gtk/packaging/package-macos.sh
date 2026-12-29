#!/usr/bin/env bash
# Builds the macOS app bundle (ad-hoc signed, arm64), zipped, into the repo root
# from an already built desktop-gtk/target/release/komakit-gtk and staged
# dist/komakit-desktop/desktop-core-sidecar (with bundled jre/).
# GTK and libadwaita come from Homebrew (CI: macos-15).
#
#   KomaKit.app/Contents/
#     MacOS/      launcher (desktop-gtk/packaging/macos/launcher.sh),
#                 komakit-gtk-bin, and desktop-core-sidecar/
#     Frameworks/ every Homebrew dylib komakit-gtk-bin and loaders need
#     Resources/  icon, GSettings schemas, Adwaita/hicolor icons,
#                 gdk-pixbuf loaders, INSTALL-macos.txt, LICENSE
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' desktop-gtk/Cargo.toml | head -n 1)"
[ -n "$VERSION" ] || { echo "could not read version from desktop-gtk/Cargo.toml" >&2; exit 1; }

BREW="$(brew --prefix)"
BIN="desktop-gtk/target/release/komakit-gtk"
SIDECAR="dist/komakit-desktop/desktop-core-sidecar"
DIST="dist"
app="$DIST/KomaKit.app"
contents="$app/Contents"

[ -x "$BIN" ] || { echo "missing $BIN (cargo build --release)" >&2; exit 1; }
[ -d "$SIDECAR" ] || { echo "missing $SIDECAR" >&2; exit 1; }
[ -d "$SIDECAR/jre" ] || { echo "missing bundled JRE at $SIDECAR/jre" >&2; exit 1; }

rm -rf "$app"
mkdir -p "$contents/MacOS" "$contents/Frameworks" "$contents/Resources"

sed "s/@VERSION@/$VERSION/g" desktop-gtk/packaging/macos/Info.plist > "$contents/Info.plist"
install -m755 desktop-gtk/packaging/macos/launcher.sh "$contents/MacOS/komakit-gtk"
install -m755 "$BIN" "$contents/MacOS/komakit-gtk-bin"
cp -a "$SIDECAR" "$contents/MacOS/desktop-core-sidecar"

# The app icon, from the SVG.
iconset="$DIST/KomaKit.iconset"
rm -rf "$iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    rsvg-convert -w "$size" -h "$size" desktop-gtk/packaging/rie_zel.komakit.desktop.svg \
        -o "$iconset/icon_${size}x${size}.png"
    rsvg-convert -w "$((size * 2))" -h "$((size * 2))" desktop-gtk/packaging/rie_zel.komakit.desktop.svg \
        -o "$iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$iconset" -o "$contents/Resources/KomaKit.icns"
rm -rf "$iconset"

cp desktop-gtk/packaging/INSTALL-macos.txt "$contents/Resources/INSTALL-macos.txt"
[ -f LICENSE ] && cp LICENSE "$contents/Resources/LICENSE" || true

# install_name_tool warns about every signature it breaks; all are re-signed
# at the end.
install_name_tool() {
    command install_name_tool "$@" 2> >(grep -v "invalidate the code signature" >&2)
}

# Copies a binary's Homebrew dylibs into Frameworks, recursively, and
# points its load commands at them.
declare -A copied=()
bundle_deps() {
    local file="$1" dep name self_id
    self_id="$(otool -D "$file" | tail -n +2)"
    while read -r dep; do
        case "$dep" in "$BREW"/*|@rpath/*) ;; *) continue ;; esac
        name="$(basename "$dep")"
        if [ -z "${copied[$name]:-}" ]; then
            copied[$name]=1
            local src="$dep"
            [ -e "$src" ] || src="$(find "$BREW/lib" "$BREW/opt" -name "$name" -print -quit 2>/dev/null)"
            install -m755 "$(realpath "$src")" "$contents/Frameworks/$name"
            install_name_tool -id "@rpath/$name" "$contents/Frameworks/$name"
            bundle_deps "$contents/Frameworks/$name"
        fi
        install_name_tool -change "$dep" "@rpath/$name" "$file"
    done < <(otool -L "$file" | tail -n +2 | awk '{print $1}' | grep -vxF "$self_id" || true)
}

bundle_deps "$contents/MacOS/komakit-gtk-bin"
install_name_tool -add_rpath "@executable_path/../Frameworks" "$contents/MacOS/komakit-gtk-bin"
for lib in "$contents"/Frameworks/*.dylib; do
    [ -e "$lib" ] || continue
    install_name_tool -add_rpath "@loader_path" "$lib" 2>/dev/null || true
done

# GTK runtime data.
share="$contents/Resources/share"
mkdir -p "$share/glib-2.0/schemas" "$share/icons/Adwaita" "$share/icons/hicolor"
cp "$BREW"/share/glib-2.0/schemas/org.gtk.gtk4.*.gschema.xml "$share/glib-2.0/schemas/"
glib-compile-schemas "$share/glib-2.0/schemas"
cp "$BREW/share/icons/Adwaita/index.theme" "$share/icons/Adwaita/"
cp -r "$BREW/share/icons/Adwaita/symbolic" "$share/icons/Adwaita/"
cp "$BREW/share/icons/hicolor/index.theme" "$share/icons/hicolor/"

# gdk-pixbuf loaders, with a cache template the launcher fills in.
loaders="$contents/Resources/lib/gdk-pixbuf-2.0/2.10.0"
mkdir -p "$loaders/loaders"
cp "$BREW"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.so "$loaders/loaders/"
for loader in "$loaders"/loaders/*.so; do
    install_name_tool -id "@loader_path/$(basename "$loader")" "$loader"
    bundle_deps "$loader"
    install_name_tool -add_rpath "@loader_path/../../../../../Frameworks" "$loader" 2>/dev/null || true
done
GDK_PIXBUF_MODULEDIR="$loaders/loaders" gdk-pixbuf-query-loaders |
    sed "s|$(cd "$loaders/loaders" && pwd)|@LOADERS@|g" > "$loaders/loaders.cache.in"

# Verify no Homebrew paths remain in any bundled binary, dylib, or loader.
leaked=0
for bin in "$contents/MacOS/komakit-gtk-bin" "$contents"/Frameworks/*.dylib "$loaders"/loaders/*.so; do
    [ -e "$bin" ] || continue
    if otool -L "$bin" | tail -n +2 | awk '{print $1}' | grep -q "^$BREW/"; then
        echo "error: leaked Homebrew path in $bin:" >&2
        otool -L "$bin" | grep "$BREW/" >&2
        leaked=1
    fi
done
[ "$leaked" -eq 0 ] || exit 1

# Lets the app update itself in place (desktop-gtk/src/update.rs).
touch "$contents/.komakit-install"

# Changed binaries lose their signature; arm64 macOS won't run unsigned
# code, so sign ad hoc (not notarized: first launch needs right-click -> Open).
codesign --force --deep --sign - "$app"

# ditto keeps the bundle's symlinks and signature intact, like Finder's
# own "Compress".
asset="komakit-desktop-v${VERSION}-macos-arm64.zip"
rm -f "$asset"
ditto -c -k --keepParent "$app" "$asset"
ls -lh "$asset"
