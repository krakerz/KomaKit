#!/usr/bin/env bash
# Builds the macOS app bundle (ad-hoc signed, arm64), zipped, into the repo root
# from an already built desktop-gtk/target/release/komakit-gtk and staged
# dist/komakit-desktop/desktop-core-sidecar (with bundled jre/).
# GTK and libadwaita come from Homebrew (CI: macos-15).
#
#   KomaKit.app/Contents/
#     Info.plist
#     MacOS/      komakit-gtk (direct Mach-O arm64 executable — nothing else)
#     Frameworks/ every Homebrew dylib komakit-gtk and loaders need (flat)
#     Resources/  icon, GSettings schemas, Adwaita/hicolor icons,
#                 gdk-pixbuf loaders, desktop-core-sidecar/, .komakit-install,
#                 INSTALL-macos.txt, LICENSE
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
install -m755 "$BIN" "$contents/MacOS/komakit-gtk"

# Bundle the sidecar and JRE under Resources/ so Contents/MacOS/ contains only
# the main Mach-O executable and dotted JRE legal dirs never confuse codesign.
cp -a "$SIDECAR" "$contents/Resources/desktop-core-sidecar"
rm -rf "$contents/Resources/desktop-core-sidecar/jre/legal"
rm -f "$contents/Resources/desktop-core-sidecar/bin/desktop-core.bat" \
      "$contents/Resources/desktop-core-sidecar/bin/desktop-core.args"
chmod 755 "$contents/Resources/desktop-core-sidecar/bin/desktop-core"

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
# bottom-up at the end.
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

bundle_deps "$contents/MacOS/komakit-gtk"
install_name_tool -add_rpath "@executable_path/../Frameworks" "$contents/MacOS/komakit-gtk"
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

# gdk-pixbuf loaders: query Homebrew's unmodified directory first to avoid
# loading duplicate libgio Objective-C classes from the relocated copies.
loaders="$contents/Resources/lib/gdk-pixbuf-2.0/2.10.0"
brew_loaders="$BREW/lib/gdk-pixbuf-2.0/2.10.0/loaders"
mkdir -p "$loaders/loaders"
GDK_PIXBUF_MODULEDIR="$brew_loaders" gdk-pixbuf-query-loaders |
    sed "s|$brew_loaders|@LOADERS@|g" > "$loaders/loaders.cache.in"
grep -q '@LOADERS@/libpixbufloader_svg.so' "$loaders/loaders.cache.in" || {
    echo "error: SVG pixbuf loader missing from loaders.cache.in" >&2
    exit 1
}
cp "$brew_loaders"/*.so "$loaders/loaders/"
for loader in "$loaders"/loaders/*.so; do
    install_name_tool -id "@loader_path/$(basename "$loader")" "$loader"
    bundle_deps "$loader"
    install_name_tool -add_rpath "@loader_path/../../../../../Frameworks" "$loader" 2>/dev/null || true
done

# Verify bundle structure: MacOS/ and Frameworks/ must contain no subdirectories.
bad_dirs="$(find "$contents/MacOS" "$contents/Frameworks" -mindepth 1 -maxdepth 1 -type d)"
if [ -n "$bad_dirs" ]; then
    echo "error: unexpected subdirectories in MacOS/ or Frameworks/:" >&2
    echo "$bad_dirs" >&2
    exit 1
fi

# Verify no Homebrew paths leak and every @rpath dependency exists in Frameworks/.
bad_links=0
for bin in "$contents/MacOS/komakit-gtk" "$contents"/Frameworks/*.dylib "$loaders"/loaders/*.so; do
    [ -e "$bin" ] || continue
    while read -r dep; do
        case "$dep" in
            "$BREW"/*)
                echo "error: leaked Homebrew path in $bin: $dep" >&2
                bad_links=1
                ;;
            @rpath/*)
                libname="$(basename "$dep")"
                if [ ! -e "$contents/Frameworks/$libname" ]; then
                    echo "error: missing @rpath dependency in $bin: $dep" >&2
                    bad_links=1
                fi
                ;;
        esac
    done < <(otool -L "$bin" | tail -n +2 | awk '{print $1}' || true)
done
[ "$bad_links" -eq 0 ] || exit 1

# Lets the app update itself in place (desktop-gtk/src/update.rs).
touch "$contents/Resources/.komakit-install"

# Bottom-up ad-hoc signing (no --deep during signing) so arm64 macOS runs
# every bundled Mach-O file cleanly.
xattr -cr "$app"

while IFS= read -r -d '' f; do
    if file -b "$f" | grep -q "Mach-O"; then
        codesign --force --sign - "$f"
    fi
done < <(find "$contents/Resources" "$contents/Frameworks" -type f -print0)

codesign --force --sign - "$contents/MacOS/komakit-gtk"
codesign --force --sign - "$app"
codesign --verify --deep --strict --verbose=2 "$app"

# ditto keeps the bundle's symlinks and signature intact, like Finder's
# own "Compress".
asset="komakit-desktop-v${VERSION}-macos-arm64.zip"
rm -f "$asset"
ditto -c -k --keepParent "$app" "$asset"
ls -lh "$asset"
