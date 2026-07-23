#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ARCH="$(uname -m)"
MODE="${1:---all}"

case "$ARCH" in
  x86_64)
    LINUX_TARGET="x86_64-unknown-linux-gnu"
    WINDOWS_TARGET="x86_64-pc-windows-msvc"
    RELEASE_ARCH="x86_64"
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
find "$DIST_ROOT" -maxdepth 1 -type f \
  \( -name '*-x86_64-linux.tar.gz' -o -name '*-x86_64-windows.zip' \) \
  -delete
rm -f "$DIST_ROOT/SHA256SUMS"

if [[ "$MODE" != "--linux" ]] && ! cargo xwin --version >/dev/null 2>&1; then
  echo "Windows releases require cargo-xwin." >&2
  echo "Install it with: cargo install --locked cargo-xwin" >&2
  exit 1
fi

package_linux() {
  local package="pudu-transcript-$RELEASE_ARCH-linux"
  local stage="$DIST_ROOT/$package"

  cargo build \
    --manifest-path "$ROOT/Cargo.toml" \
    --release \
    --target "$LINUX_TARGET"

  rm -rf "$stage"
  mkdir -p "$stage"
  install -m 755 \
    "$ROOT/target/$LINUX_TARGET/release/pudu-transcript" \
    "$stage/pudu-transcript"

  tar -C "$DIST_ROOT" -czf "$DIST_ROOT/$package.tar.gz" "$package"
  rm -rf "$stage"
}

package_windows() {
  local package="pudu-transcript-$RELEASE_ARCH-windows"
  local stage="$DIST_ROOT/$package"

  rustup target add "$WINDOWS_TARGET"
  cargo xwin build \
    --manifest-path "$ROOT/Cargo.toml" \
    --release \
    --target "$WINDOWS_TARGET"

  rm -rf "$stage"
  mkdir -p "$stage"
  install -m 755 \
    "$ROOT/target/$WINDOWS_TARGET/release/pudu-transcript.exe" \
    "$stage/pudu-transcript.exe"

  (
    cd "$DIST_ROOT"
    rm -f "$package.zip"
    zip -qr "$package.zip" "$package"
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

(
  cd "$DIST_ROOT"
  shopt -s nullglob
  artifacts=(pudu-transcript-*.tar.gz pudu-transcript-*.zip)
  if ((${#artifacts[@]})); then
    sha256sum "${artifacts[@]}" > SHA256SUMS
  fi
)

echo "Release artifacts: $DIST_ROOT"
