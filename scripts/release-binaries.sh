#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"
ARCH="$(uname -m)"
MODE="${1:---all}"

case "$ARCH" in
  "$PUDU_RELEASE_ARCH")
    LINUX_TARGET="x86_64-unknown-linux-gnu"
    WINDOWS_TARGET="x86_64-pc-windows-msvc"
    ;;
  *)
    echo "Unsupported host architecture: $ARCH" >&2
    echo "This release command currently supports x86_64 hosts." >&2
    exit 1
    ;;
esac

case "$MODE" in
  --all|--linux|--windows) ;;
  *)
    echo "Usage: scripts/release-binaries.sh [--all|--linux|--windows]" >&2
    exit 1
    ;;
esac

DIST_ROOT="$ROOT/dist/releases"
mkdir -p "$DIST_ROOT"
# Keep the release directory limited to artifacts produced by this run.
rm -f \
  "$DIST_ROOT/$PUDU_LINUX_ARCHIVE" \
  "$DIST_ROOT/$PUDU_WINDOWS_ARCHIVE" \
  "$DIST_ROOT/$PUDU_MANIFEST_FILE" \
  "$DIST_ROOT/$PUDU_CHECKSUMS_FILE"

if [[ "$MODE" != "--linux" ]] && ! cargo xwin --version >/dev/null 2>&1; then
  echo "Windows releases require cargo-xwin." >&2
  echo "Install it with: cargo install --locked cargo-xwin" >&2
  exit 1
fi

package_linux() {
  local package="$PUDU_LINUX_PACKAGE"
  local stage="$DIST_ROOT/$package"

  cargo build \
    --manifest-path "$ROOT/Cargo.toml" \
    --release \
    --target "$LINUX_TARGET"

  rm -rf "$stage"
  mkdir -p "$stage"
  install -m 755 \
    "$ROOT/target/$LINUX_TARGET/release/$PUDU_LINUX_BINARY" \
    "$stage/$PUDU_LINUX_BINARY"

  tar -C "$DIST_ROOT" -czf "$DIST_ROOT/$PUDU_LINUX_ARCHIVE" "$package"
  rm -rf "$stage"
}

package_windows() {
  local package="$PUDU_WINDOWS_PACKAGE"
  local stage="$DIST_ROOT/$package"

  rustup target add "$WINDOWS_TARGET"
  cargo xwin build \
    --manifest-path "$ROOT/Cargo.toml" \
    --release \
    --target "$WINDOWS_TARGET"

  rm -rf "$stage"
  mkdir -p "$stage"
  install -m 755 \
    "$ROOT/target/$WINDOWS_TARGET/release/$PUDU_WINDOWS_BINARY" \
    "$stage/$PUDU_WINDOWS_BINARY"

  (
    cd "$DIST_ROOT"
    rm -f "$PUDU_WINDOWS_ARCHIVE"
    zip -qr "$PUDU_WINDOWS_ARCHIVE" "$package"
  )
  rm -rf "$stage"
}

case "$MODE" in
  --all)
    package_linux
    package_windows
    ;;
  --linux)
    package_linux
    ;;
  --windows)
    package_windows
    ;;
esac

install -m 644 \
  "$ROOT/packaging/$PUDU_MANIFEST_FILE" \
  "$DIST_ROOT/$PUDU_MANIFEST_FILE"

(
  cd "$DIST_ROOT"
  artifacts=("$PUDU_MANIFEST_FILE")
  [[ -f "$PUDU_LINUX_ARCHIVE" ]] && artifacts+=("$PUDU_LINUX_ARCHIVE")
  [[ -f "$PUDU_WINDOWS_ARCHIVE" ]] && artifacts+=("$PUDU_WINDOWS_ARCHIVE")
  sha256sum "${artifacts[@]}" > "$PUDU_CHECKSUMS_FILE"
)

echo "Release artifacts: $DIST_ROOT"
