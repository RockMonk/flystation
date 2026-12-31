#!/usr/bin/env bash
# Reproducible AppImage build for FlyStation (Linux x86_64).
#
# Usage: packaging/build-appimage.sh
# Output: target/FlyStation-<version>-x86_64.AppImage
#
# Bundles the GUI, daemon and CLI into usr/bin (the GUI auto-starts the daemon
# as a sibling executable). The GUI (iced/winit) loads X11/Wayland client
# libraries from the host at runtime, so a desktop session is required.
# libudev is bundled for the daemon; other host libraries are expected present.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"
ARCH="x86_64"
APPDIR="$ROOT/target/AppDir"
APPIMAGETOOL="${APPIMAGETOOL:-$ROOT/target/appimagetool-x86_64.AppImage}"
OUT="$ROOT/target/FlyStation-${VERSION}-${ARCH}.AppImage"

echo "==> building release binaries (version $VERSION)"
cargo build --release

echo "==> assembling AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps" \
  "$APPDIR/usr/share/icons/hicolor/128x128/apps" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -m755 target/release/flystation-ui target/release/flystationd target/release/flystation-cli "$APPDIR/usr/bin/"
install -m644 contrib/applications/flystation.desktop "$APPDIR/usr/share/applications/flystation.desktop"
sed -i 's/^Icon=.*/Icon=flystation/' "$APPDIR/usr/share/applications/flystation.desktop"
install -m644 packaging/flystation-256.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/flystation.png"
install -m644 packaging/flystation-128.png "$APPDIR/usr/share/icons/hicolor/128x128/apps/flystation.png"
install -m644 packaging/flystation.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/flystation.svg"
cp packaging/flystation-256.png "$APPDIR/.DirIcon"
install -m755 packaging/AppRun "$APPDIR/AppRun"
# appimagetool also expects the desktop file and a root-level icon named after
# the Icon= key (flystation.png) at the AppDir root.
cp "$APPDIR/usr/share/applications/flystation.desktop" "$APPDIR/flystation.desktop"
cp packaging/flystation-256.png "$APPDIR/flystation.png"

echo "==> bundling non-core shared libraries"
# Daemon links libudev; bundle it (and libcap, its dependency) so the AppImage
# runs on hosts without systemd-libs dev packages. Core glibc stays on the host.
# Read the ldconfig cache once; awk scans it fully (no early exit, which would
# SIGPIPE under `set -o pipefail`).
ldcache="$(ldconfig -p 2>/dev/null || true)"
for lib in libudev.so.1 libcap.so.2; do
  p="$(printf '%s\n' "$ldcache" | awk -v l="$lib" '$1 == l && !found {print $NF; found=1}')"
  if [ -n "$p" ] && [ -f "$p" ]; then
    cp -L "$p" "$APPDIR/usr/lib/"
    echo "    bundled $lib"
  fi
done

echo "==> fetching appimagetool (if needed)"
if [ ! -x "$APPIMAGETOOL" ]; then
  # Pinned SHA-256 of the `continuous` x86_64 build fetched 2026-12-31.
  # The upstream URL is mutable, so a mismatch must abort the build rather
  # than silently packaging an unverified tool. Override with
  # APPIMAGETOOL_SHA256 when upstream publishes a new build.
  APPIMAGETOOL_SHA256="${APPIMAGETOOL_SHA256:-b90f4a8b18967545fda78a445b27680a1642f1ef9488ced28b65398f2be7add2}"
  curl -fsSL -o "$APPIMAGETOOL" \
    https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage
  if command -v sha256sum >/dev/null 2>&1; then
    echo "$APPIMAGETOOL_SHA256  $APPIMAGETOOL" | sha256sum -c - || {
      echo "ERROR: appimagetool SHA-256 mismatch; refusing to use unverified download" >&2
      rm -f "$APPIMAGETOOL"
      exit 1
    }
  else
    echo "WARNING: sha256sum not found; cannot verify appimagetool checksum" >&2
  fi
  chmod +x "$APPIMAGETOOL"
fi

echo "==> packaging AppImage"
ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT"
chmod +x "$OUT"
echo "==> done: $OUT"
ls -la "$OUT"
