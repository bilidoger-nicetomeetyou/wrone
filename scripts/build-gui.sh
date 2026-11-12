#!/usr/bin/env bash
# Build the GTK4/libadwaita settings window (W-022).
#
# The default workspace build never links GTK. This script builds only
# `wrone-settings` with `--features gui`, either on the host when the
# development headers and pkg-config are present, or in the checked-in Ubuntu
# 26.04 container image. It never installs packages on the host (no sudo).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"

DEBUG=0
case "${1:-}" in
  "") ;;
  --debug) DEBUG=1 ;;
  -h|--help)
    cat <<'EOF'
usage: build-gui.sh [--debug]

  --debug   build the debug profile instead of release

The script uses the host toolchain when pkg-config can resolve gtk4 and
libadwaita-1. Otherwise it runs the same cargo command inside the
`wrone-gtk-dev` Docker image. Set WRONE_GTK_IMAGE to override the image name.
EOF
    exit 0
    ;;
  *) echo "build-gui: unknown argument: $1" >&2; exit 2 ;;
esac

PROFILE=release
CARGO_PROFILE=(--release)
if [[ "$DEBUG" -eq 1 ]]; then
  PROFILE=debug
  CARGO_PROFILE=()
fi

TARGET_ROOT="${CARGO_TARGET_DIR:-$ROOT/target}"
[[ "$TARGET_ROOT" == /* ]] || TARGET_ROOT="$ROOT/$TARGET_ROOT"
export CARGO_TARGET_DIR="$TARGET_ROOT"
mkdir -p "$TARGET_ROOT"

build_host() {
  cargo build --locked "${CARGO_PROFILE[@]}" -p wrone-ui --features gui --bin wrone-settings
}

build_docker() {
  local image="${WRONE_GTK_IMAGE:-wrone-gtk-dev}"
  command -v docker >/dev/null 2>&1 || {
    echo "build-gui: pkg-config/GTK headers are missing and docker is unavailable" >&2
    echo "build-gui: install libgtk-4-dev libadwaita-1-dev pkg-config or Docker" >&2
    exit 1
  }
  if ! docker image inspect "$image" >/dev/null 2>&1; then
    echo "== building $image from scripts/gtk-dev.Dockerfile =="
    docker build -t "$image" -f "$ROOT/scripts/gtk-dev.Dockerfile" "$ROOT/scripts"
  fi

  local host_path="$PATH"
  echo "== building wrone-settings ($PROFILE) in $image =="
  docker run --rm \
    --user "$(id -u):$(id -g)" \
    -e HOME=/tmp \
    -e "CARGO_HOME=$HOME/.cargo" \
    -e "RUSTUP_HOME=$HOME/.rustup" \
    -e "RUSTUP_TOOLCHAIN=$RUSTUP_TOOLCHAIN" \
    -e "CARGO_NET_OFFLINE=${CARGO_NET_OFFLINE:-}" \
    -e "CARGO_TARGET_DIR=$TARGET_ROOT" \
    -e "PATH=$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    -e "HOST_PATH=$host_path" \
    -v "$ROOT:$ROOT" \
    -v "$TARGET_ROOT:$TARGET_ROOT" \
    -v "$HOME/.cargo:$HOME/.cargo" \
    -v "$HOME/.rustup:$HOME/.rustup" \
    -w "$ROOT" \
    "$image" \
    cargo build --locked "${CARGO_PROFILE[@]}" -p wrone-ui --features gui --bin wrone-settings
}

if command -v pkg-config >/dev/null 2>&1 \
  && pkg-config --exists gtk4 libadwaita-1; then
  echo "== building wrone-settings ($PROFILE) on the host =="
  build_host
else
  build_docker
fi

BIN="$TARGET_ROOT/$PROFILE/wrone-settings"
[[ -x "$BIN" ]] || {
  echo "build-gui: expected $BIN after the build" >&2
  exit 1
}
echo "built: $BIN"
