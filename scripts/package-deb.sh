#!/usr/bin/env bash
# Build the Wrone .deb package (W-018).
#
# The default build is the real offline engine: sherpa-onnx (ASR + Kokoro) and
# the llama.cpp sidecar lifecycle. It fails instead of silently packaging the
# mock pipeline. The sherpa shared objects are bundled under
# /usr/lib/wrone and the binaries carry an $ORIGIN/../lib/wrone RUNPATH, so
# the package works for /usr and for a no-sudo ~/.local install.
#
# `--mock` is only for structural CI checks; it prints a warning and produces
# a package without real speech engines.
#
# The output is never overwritten implicitly: a published artifact is consumed
# through SHA256SUMS/release manifests, and a silent rebuild changes the bytes.
# Release rebuilds must pass --force; card-local builds must set WRONE_VERSION.
#
# `--reproducible` sets SOURCE_DATE_EPOCH from the source commit, remaps build
# paths, normalizes staged mtimes and asks dpkg-deb for uniform compression.
# Use a fresh --target-dir for each build when checking reproducibility.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

umask 022
export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

MOCK=0
FORCE=0
REPRODUCIBLE=0
CLEAN=0
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUTPUT=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --mock) MOCK=1 ;;
    --force) FORCE=1 ;;
    --reproducible) REPRODUCIBLE=1 ;;
    --clean) CLEAN=1 ;;
    --target-dir)
      [[ $# -ge 2 ]] || { echo "package-deb: --target-dir needs a value" >&2; exit 2; }
      TARGET_DIR="$2"
      shift
      ;;
    --target-dir=*) TARGET_DIR="${1#*=}" ;;
    --output)
      [[ $# -ge 2 ]] || { echo "package-deb: --output needs a value" >&2; exit 2; }
      OUTPUT="$2"
      shift
      ;;
    --output=*) OUTPUT="${1#*=}" ;;
    -h|--help)
      cat <<'EOF'
usage: package-deb.sh [--mock] [--force] [--reproducible]
                      [--clean] [--target-dir DIR] [--output FILE]

  --mock          build the deterministic mock pipeline instead of the real
                  sherpa-onnx + llama.cpp engines (structural checks only)
  --force         overwrite an existing output package
                  (only for an intentional release rebuild)
  --reproducible  pin SOURCE_DATE_EPOCH, remap build paths, normalize staged
                  mtimes and use uniform dpkg-deb compression
  --clean         remove the target directory before building (never point
                  this at a directory you want to keep)
  --target-dir    cargo target directory (default: $CARGO_TARGET_DIR or
                  <repo>/target)
  --output        write the .deb to this path instead of dist/

environment:
  WRONE_VERSION             package version override for card-local builds,
                            for example 0.2.0-preview.2-w030-local
  WRONE_SOURCE_DATE_EPOCH   override the reproducible build epoch
EOF
      exit 0
      ;;
    *) echo "package-deb: unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

die() {
  echo "package-deb: $*" >&2
  exit 1
}

for cmd in cargo dpkg-deb python3 readelf; do
  command -v "$cmd" >/dev/null 2>&1 || die "$cmd is required"
done

VERSION="${WRONE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
[[ -n "$VERSION" ]] || die "cannot read the workspace version from Cargo.toml"
ARCH="$(dpkg --print-architecture)"
PACKAGE_VERSION="$VERSION"
if [[ "$MOCK" -eq 1 ]]; then
  PACKAGE_VERSION="${VERSION}+mock"
fi
DIST="$ROOT/dist"
STAGE="$DIST/stage/wrone_${PACKAGE_VERSION}_${ARCH}"
if [[ -n "$OUTPUT" ]]; then
  DEB="$OUTPUT"
else
  DEB="$DIST/wrone_${PACKAGE_VERSION}_${ARCH}.deb"
fi
case "$DEB" in
  /*) ;;
  *) DEB="$ROOT/$DEB" ;;
esac
DOC="$STAGE/usr/share/doc/wrone"

[[ "$TARGET_DIR" == /* ]] || TARGET_DIR="$ROOT/$TARGET_DIR"
[[ -n "$TARGET_DIR" && "$TARGET_DIR" != "/" && "$TARGET_DIR" != "$ROOT" ]] \
  || die "refusing to use $TARGET_DIR as a cargo target directory"
export CARGO_TARGET_DIR="$TARGET_DIR"
BIN_DIR="$CARGO_TARGET_DIR/release"

if [[ "$REPRODUCIBLE" -eq 1 ]]; then
  command -v git >/dev/null 2>&1 || die "git is required for --reproducible"
  SOURCE_DATE_EPOCH="${WRONE_SOURCE_DATE_EPOCH:-$(git -C "$ROOT" log -1 --format=%ct)}"
  [[ "$SOURCE_DATE_EPOCH" =~ ^[0-9]+$ ]] \
    || die "invalid SOURCE_DATE_EPOCH: $SOURCE_DATE_EPOCH"
  export SOURCE_DATE_EPOCH
  export TZ=UTC
  export LC_ALL=C
  REMAP_ROOT="${WRONE_REMAP_ROOT:-/wrone}"
  RUSTFLAGS="${RUSTFLAGS:-}"
  RUSTFLAGS+=" --remap-path-prefix=$ROOT=$REMAP_ROOT"
  RUSTFLAGS+=" --remap-path-prefix=$HOME/.cargo=/cargo"
  RUSTFLAGS+=" --remap-path-prefix=$HOME/.rustup=/rustup"
  export RUSTFLAGS
  echo "== reproducible: SOURCE_DATE_EPOCH=$SOURCE_DATE_EPOCH remap=$ROOT=$REMAP_ROOT =="
fi

if [[ "$CLEAN" -eq 1 ]]; then
  echo "== clean cargo target: $CARGO_TARGET_DIR =="
  rm -rf "$CARGO_TARGET_DIR"
fi

if [[ ( -e "$DEB" || -L "$DEB" ) && "$FORCE" -ne 1 ]]; then
  die "refusing to overwrite $DEB; pass --force for an intentional release rebuild, or set WRONE_VERSION for a card-local build"
fi
mkdir -p "$(dirname "$DEB")"

rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/lib/systemd/user" \
  "$STAGE/usr/lib/wrone" "$STAGE/usr/share/ibus/component" \
  "$STAGE/usr/share/locale" "$STAGE/usr/share/wrone" "$DOC"

echo "== version: $VERSION ($ARCH) =="

if [[ "$MOCK" -eq 0 ]]; then
  LIB_DIR="${SHERPA_ONNX_LIB_DIR:-${WRONE_NATIVE_LIB_DIR:-}}"
  if [[ -z "$LIB_DIR" ]]; then
    LIB_DIR="$(find "$HOME/.local/lib" -maxdepth 4 -type d \
      -path '*/site-packages/sherpa_onnx/lib' 2>/dev/null | sort | tail -1 || true)"
  fi
  [[ -n "$LIB_DIR" && -d "$LIB_DIR" ]] || die \
    "sherpa-onnx libraries not found; set SHERPA_ONNX_LIB_DIR (see README)"
  for lib in libsherpa-onnx-c-api.so libonnxruntime.so; do
    [[ -f "$LIB_DIR/$lib" ]] || die "missing $LIB_DIR/$lib"
  done
  export SHERPA_ONNX_LIB_DIR="$LIB_DIR"
  echo "== native libraries: $LIB_DIR =="

  echo "== build real engine (sherpa,llama) =="
  # Keep the developer's library path out of the package. The explicit link
  # argument below is the only rpath the release binary needs.
  export WRONE_PACKAGE_BUILD=1
  cargo rustc --release --offline --locked -p wrone-cli --features sherpa,llama -- \
    '-Clink-arg=-Wl,-rpath,$ORIGIN/../lib/wrone'

  install -m 0644 "$LIB_DIR/libsherpa-onnx-c-api.so" "$STAGE/usr/lib/wrone/"
  install -m 0644 "$LIB_DIR/libonnxruntime.so" "$STAGE/usr/lib/wrone/"
else
  echo "WARNING: --mock packages the mock pipeline, not the release engine" >&2
  echo "== build mock engine =="
  cargo build --release --offline --locked -p wrone-cli
fi

echo "== build IME and tray =="
cargo build --release --offline --locked -p wrone-ime
cargo build --release --offline --locked -p wrone-ui --bin wrone-tray

echo "== compile locale catalogs =="
[[ -f po/LINGUAS ]] || die "missing po/LINGUAS"
while read -r raw_lang; do
  lang="${raw_lang%%#*}"
  for token in $lang; do
    [[ -f "po/$token.po" ]] || die "missing po/$token.po"
    locale_dir="$STAGE/usr/share/locale/$token/LC_MESSAGES"
    install -d -m 0755 "$locale_dir"
    "$BIN_DIR/wrone" compile-po "po/$token.po" "$locale_dir/wrone.mo"
    chmod 0644 "$locale_dir/wrone.mo"
  done
done < po/LINGUAS

echo "== build GTK settings window =="
# The settings binary is behind the `gui` feature and needs GTK system
# headers. On this host those live in the checked-in Ubuntu 26.04 Docker
# image; build-gui.sh falls back to the host toolchain when pkg-config can
# resolve gtk4 and libadwaita-1.
WRONE_GTK_IMAGE="${WRONE_GTK_IMAGE:-wrone-gtk-dev}" bash scripts/build-gui.sh

[[ -x "$BIN_DIR/wrone" ]] || die "$BIN_DIR/wrone is missing"
[[ -x "$BIN_DIR/wrone-ibus" ]] || die "$BIN_DIR/wrone-ibus is missing"
[[ -x "$BIN_DIR/wrone-tray" ]] || die "$BIN_DIR/wrone-tray is missing"
[[ -x "$BIN_DIR/wrone-settings" ]] || die "$BIN_DIR/wrone-settings is missing"

install -m 0755 "$BIN_DIR/wrone" "$STAGE/usr/bin/wrone"
install -m 0755 "$BIN_DIR/wrone-ibus" "$STAGE/usr/bin/wrone-ibus"
install -m 0755 "$BIN_DIR/wrone-tray" "$STAGE/usr/bin/wrone-tray"
install -m 0755 "$BIN_DIR/wrone-settings" "$STAGE/usr/bin/wrone-settings"
install -m 0755 packaging/wrone-daemon "$STAGE/usr/bin/wrone-daemon"
# Complete uninstall helper: apt only owns /usr, so the per-user install and
# the per-user state need a script that runs as the desktop user.
install -m 0755 scripts/uninstall-user.sh "$STAGE/usr/bin/wrone-uninstall"

# The checked-in unit keeps /usr/bin/env so `systemd-analyze verify` works in
# a source checkout. Packages get an absolute path, which is valid in /usr.
sed 's|^ExecStart=.*|ExecStart=/usr/bin/wrone daemon --foreground|' \
  packaging/wrone-daemon.service >"$STAGE/usr/lib/systemd/user/wrone-daemon.service"
sed 's|^ExecStart=.*|ExecStart=/usr/bin/wrone-tray|' \
  packaging/wrone-tray.service >"$STAGE/usr/lib/systemd/user/wrone-tray.service"
chmod 0644 "$STAGE/usr/lib/systemd/user/wrone-daemon.service" \
  "$STAGE/usr/lib/systemd/user/wrone-tray.service"

install -m 0644 packaging/wrone-ibus.component.xml \
  "$STAGE/usr/share/wrone/wrone-ibus.component.xml.in"
python3 packaging/render-component.py \
  packaging/wrone-ibus.component.xml \
  "$STAGE/usr/share/ibus/component/wrone-ibus.component.xml" \
  /usr/bin/wrone-ibus

install -m 0644 packaging/config.toml.example "$STAGE/usr/share/wrone/config.toml.example"
install -m 0644 packaging/daemon.env.example "$STAGE/usr/share/wrone/daemon.env.example"
install -m 0644 framework/models.toml "$STAGE/usr/share/wrone/models.toml"
install -m 0644 packaging/copyright "$DOC/copyright"
install -m 0644 LICENSE-MIT "$DOC/LICENSE-MIT"
install -m 0644 LICENSE-APACHE "$DOC/LICENSE-APACHE"
install -m 0644 packaging/licenses/LICENSE-sherpa-onnx "$DOC/LICENSE-SHERPA-ONNX"
install -m 0644 packaging/licenses/LICENSE-onnxruntime "$DOC/LICENSE-ONNXRUNTIME"
install -m 0644 README.md "$DOC/README.md"
install -m 0644 PRIVACY.md "$DOC/PRIVACY.md"

# `du` counts filesystem allocation, which depends on the host filesystem and
# build directory and breaks byte-for-byte reproducibility. Debian defines
# Installed-Size as an estimate in KiB, so sum the apparent sizes of regular
# files and round each file up to the next KiB. The package currently has no
# symlinks; if any are added, include their target lengths explicitly.
INSTALLED_SIZE="$(find "$STAGE/usr" -type f -printf '%s\n' \
  | awk '{ total += int(($1 + 1023) / 1024) } END { print total + 0 }')"
cat >"$STAGE/DEBIAN/control" <<EOF
Package: wrone
Version: $PACKAGE_VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Maintainer: Wrone Contributors <325504148+bilidoger-nicetomeetyou@users.noreply.github.com>
Installed-Size: $INSTALLED_SIZE
Depends: pipewire-bin, ibus, curl, libc6, libgcc-s1, libstdc++6, libgtk-4-1, libadwaita-1-0 (>= 1.4.0)
Recommends: gnome-shell-extension-appindicator
Homepage: https://github.com/bilidoger-nicetomeetyou/wrone
Description: Offline Chinese/English voice input for Ubuntu
 Wrone is a fully offline voice input method for GNOME Wayland. It commits
 text directly through IBus, uses sherpa-onnx for streaming Chinese/English
 speech recognition, and can polish and speak the result with local
 llama.cpp models.
 .
 The package contains the daemon, IBus engine, tray, GTK settings window and
 user services, but no model files. Import models with "wrone models import"
 after installing.
EOF

echo "== build package =="
cat >"$STAGE/DEBIAN/postrm" <<'EOF'
#!/bin/sh
# apt owns /usr only. The daemon, tray and IBus engine also write per-user
# state, so a plain "apt remove wrone" is not a complete uninstall. Say so
# instead of leaving a running engine behind silently.
set -e
case "$1" in
  remove|purge)
    cat >&2 <<'MSG'
wrone: the system package is removed, but per-user state is not owned by apt:
  ~/.config/wrone            configuration
  ~/.cache/wrone             caches (TTS audio, model progress)
  ~/.local/share/wrone       model links, install manifest
  ~/.local/share/ibus/component/wrone-ibus.component.xml   (no-sudo install)
  ~/.config/systemd/user/wrone-*.service                   (no-sudo install)
  ~/.cache/ibus/bus/registry                               IBus engine registry
Finish the cleanup as your desktop user:
  rm -rf ~/.config/wrone ~/.cache/wrone ~/.local/share/wrone
  rm -f  ~/.local/share/ibus/component/wrone-ibus.component.xml
  systemctl --user disable --now wrone-daemon.service wrone-tray.service
  ibus write-cache
MSG
    ;;
esac
exit 0
EOF
chmod 0755 "$STAGE/DEBIAN/postrm"

if [[ "$REPRODUCIBLE" -eq 1 ]]; then
  find "$STAGE" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
  dpkg-deb --root-owner-group --uniform-compression --build "$STAGE" "$DEB" >/dev/null
else
  dpkg-deb --root-owner-group --build "$STAGE" "$DEB" >/dev/null
fi

echo "== self-check: metadata =="
[[ "$(dpkg-deb --field "$DEB" Package)" == "wrone" ]] || die "wrong package name"
[[ "$(dpkg-deb --field "$DEB" Version)" == "$PACKAGE_VERSION" ]] || die "wrong version"
[[ "$(dpkg-deb --field "$DEB" Architecture)" == "$ARCH" ]] || die "wrong architecture"
DEPENDS="$(dpkg-deb --field "$DEB" Depends)"
[[ "$DEPENDS" == *pipewire-bin* ]] || die "Depends is missing pipewire-bin"
[[ "$DEPENDS" == *ibus* ]] || die "Depends is missing ibus"
[[ "$DEPENDS" == *curl* ]] || die "Depends is missing curl (model downloads, ADR-014)"
[[ "$DEPENDS" == *libgtk-4-1* ]] || die "Depends is missing the GTK4 runtime"
[[ "$DEPENDS" == *libadwaita-1-0* ]] || die "Depends is missing the libadwaita runtime"
[[ "$DEPENDS" != *libgtk-4-dev* && "$DEPENDS" != *libadwaita-1-dev* && "$DEPENDS" != *pkg-config* ]] \
  || die "Depends includes GTK development packages"
echo "ok: Package=wrone Version=$PACKAGE_VERSION Architecture=$ARCH"
echo "ok: Depends=$DEPENDS"

echo "== self-check: contents =="
dpkg-deb --contents "$DEB" >/dev/null
CONTENTS="$(dpkg-deb --fsys-tarfile "$DEB" | tar -tf -)"
for path in \
  ./usr/bin/wrone \
  ./usr/bin/wrone-daemon \
  ./usr/bin/wrone-ibus \
  ./usr/bin/wrone-tray \
  ./usr/bin/wrone-settings \
  ./usr/bin/wrone-uninstall \
  ./usr/lib/systemd/user/wrone-daemon.service \
  ./usr/lib/systemd/user/wrone-tray.service \
  ./usr/share/ibus/component/wrone-ibus.component.xml \
  ./usr/share/wrone/config.toml.example \
  ./usr/share/wrone/daemon.env.example \
  ./usr/share/wrone/models.toml \
  ./usr/share/doc/wrone/copyright \
  ./usr/share/doc/wrone/LICENSE-MIT \
  ./usr/share/doc/wrone/LICENSE-APACHE \
  ./usr/share/doc/wrone/LICENSE-SHERPA-ONNX \
  ./usr/share/doc/wrone/LICENSE-ONNXRUNTIME \
  ./usr/share/doc/wrone/README.md \
  ./usr/share/doc/wrone/PRIVACY.md; do
  grep -qxF "$path" <<<"$CONTENTS" || die "package is missing $path"
done
if [[ "$MOCK" -eq 0 ]]; then
  for path in ./usr/lib/wrone/libsherpa-onnx-c-api.so ./usr/lib/wrone/libonnxruntime.so; do
    grep -qxF "$path" <<<"$CONTENTS" || die "package is missing $path"
  done
fi
while read -r raw_lang; do
  lang="${raw_lang%%#*}"
  for token in $lang; do
    grep -qxF "./usr/share/locale/$token/LC_MESSAGES/wrone.mo" <<<"$CONTENTS" \
      || die "package is missing locale catalog for $token"
  done
done < po/LINGUAS
if grep -Eqi '\.(onnx|gguf|safetensors|pt|wav)$' <<<"$CONTENTS"; then
  die "package contains a model or audio asset"
fi
echo "ok: all required files present; no model/audio assets"

if [[ "$MOCK" -eq 0 ]]; then
  echo "== self-check: bundled native libraries =="
  RPATH="$(readelf -d "$BIN_DIR/wrone" | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
  grep -q '\$ORIGIN/../lib/wrone' <<<"$RPATH" || die \
    "wrone binary has no \$ORIGIN/../lib/wrone RUNPATH: $RPATH"
  if tr ':' '\n' <<<"$RPATH" | grep -q '^/'; then
    die "wrone binary has an absolute RUNPATH: $RPATH"
  fi
  echo "ok: rpath=$RPATH"
fi

SETTINGS_RPATH="$(readelf -d "$BIN_DIR/wrone-settings" \
  | sed -n 's/.*\(RPATH\|RUNPATH\).*\[\(.*\)\]/\2/p')"
if tr ':' '\n' <<<"$SETTINGS_RPATH" | grep -q '^/'; then
  die "wrone-settings has an absolute RUNPATH: $SETTINGS_RPATH"
fi
echo "ok: settings rpath=${SETTINGS_RPATH:-<none>}"

echo "== package =="
ls -lh "$DEB"
dpkg-deb --info "$DEB"

if [[ "${WRONE_KEEP_STAGE:-0}" != "1" ]]; then
  rm -rf "$STAGE"
fi
echo "built: $DEB"
