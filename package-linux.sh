#!/usr/bin/env bash
# Makes the Linux release files:
#   HybridCut-linux-x64.deb      Ubuntu 22.04+, Debian 12+, Linux Mint 21+
#   HybridCut-linux-x64.tar.gz   other distributions
#
# Needs Rust, patchelf, dpkg-deb, curl and the build packages listed in README.md.
# With cargo-zigbuild installed, the result also runs on systems older than this one.
set -euo pipefail
cd "$(dirname "$0")"

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
TARGET=x86_64-unknown-linux-gnu
FF=ffmpeg-n8.0-30-g71007e6c12-linux64-gpl-shared-8.0
FF_URL=https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2025-10-31-13-40/$FF.tar.xz
FF_SHA=383ce832c45b3b2b70f915b92718daa876a5de695e1cabd9c23ddc5cfd11d8f1

if [ ! -x resources-linux/ffmpeg ]; then
    echo "== Getting FFmpeg"
    TMP=$(mktemp -d)
    curl -fL --progress-bar -o "$TMP/ff.tar.xz" "$FF_URL"
    echo "$FF_SHA  $TMP/ff.tar.xz" | sha256sum -c -
    tar xJf "$TMP/ff.tar.xz" -C "$TMP"
    cp "$TMP/$FF/bin/ffmpeg" "$TMP/$FF/bin/ffprobe" resources-linux/
    for lib in "$TMP/$FF"/lib/lib*.so.*.*; do
        name=$(patchelf --print-soname "$lib")
        cp "$lib" "resources-linux/$name"
    done
    for f in resources-linux/ffmpeg resources-linux/ffprobe resources-linux/lib*.so.*; do
        patchelf --set-rpath '$ORIGIN' "$f"
        chmod 755 "$f"
    done
fi
resources-linux/ffmpeg -hide_banner -version | head -1

echo "== Building HybridCut $VERSION"
if command -v cargo-zigbuild >/dev/null; then
    cargo zigbuild --release --target $TARGET.2.35
else
    cargo build --release --target $TARGET
fi

echo "== Packing"
OUT=dist-linux
APP=$OUT/HybridCut
DEB=$OUT/deb
rm -rf "./$APP" "./$DEB"
mkdir -p "$APP/resources"
install -m 755 target/$TARGET/release/hybridcut "$APP/hybridcut"
install -m 644 LICENSE "$APP/LICENSE.txt"
cp resources-linux/* "$APP/resources/"
cp resources/FFMPEG-LICENSE.txt "$APP/resources/"
chmod 644 "$APP"/resources/*.txt
tar czf HybridCut-linux-x64.tar.gz --owner=0 --group=0 -C "$OUT" HybridCut

mkdir -p "$DEB/DEBIAN" "$DEB/usr/lib" "$DEB/usr/bin" "$DEB/usr/share/applications" \
    "$DEB/usr/share/mime/packages" "$DEB/usr/share/icons/hicolor/512x512/apps" "$DEB/usr/share/doc/hybridcut"
cp -r "$APP" "$DEB/usr/lib/hybridcut"
mv "$DEB/usr/lib/hybridcut/LICENSE.txt" "$DEB/usr/share/doc/hybridcut/copyright"
ln -s ../lib/hybridcut/hybridcut "$DEB/usr/bin/hybridcut"
install -m 644 linux/hybridcut.desktop "$DEB/usr/share/applications/"
install -m 644 linux/hybridcut.xml "$DEB/usr/share/mime/packages/"
install -m 644 assets/icon.png "$DEB/usr/share/icons/hicolor/512x512/apps/hybridcut.png"
cat > "$DEB/DEBIAN/control" <<CONTROL
Package: hybridcut
Version: $VERSION
Architecture: amd64
Maintainer: SimooBE <372561041+SimooBE@users.noreply.github.com>
Installed-Size: $(du -sk "$DEB/usr" | cut -f1)
Section: video
Priority: optional
Homepage: https://github.com/SimooBE/HybridCut
Depends: libc6 (>= 2.35), libwebkit2gtk-4.1-0, libgtk-3-0 | libgtk-3-0t64, libxdo3, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-libav, xdg-utils
Recommends: gstreamer1.0-plugins-bad, xdg-desktop-portal-gtk | xdg-desktop-portal-backend, zenity
Description: Fast, frame-accurate video cutter
 Trim, split and join videos without re-encoding, with your quality kept.
CONTROL
dpkg-deb --root-owner-group -Zxz --build "$DEB" HybridCut-linux-x64.deb >/dev/null

echo
ls -lh HybridCut-linux-x64.tar.gz HybridCut-linux-x64.deb
