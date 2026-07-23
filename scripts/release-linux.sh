#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "$PUDU_RELEASE_ARCH" ]]; then
  echo "This release builder requires an x86_64 Linux host." >&2
  exit 1
fi

DIST_ROOT="$ROOT/dist/$PUDU_LINUX_PACKAGE"
RELEASE_ROOT="$ROOT/dist/releases"
rm -rf "$DIST_ROOT"
mkdir -p "$RELEASE_ROOT"
rm -f \
  "$RELEASE_ROOT/$PUDU_LINUX_ARCHIVE" \
  "$RELEASE_ROOT/$PUDU_MANIFEST_FILE" \
  "$RELEASE_ROOT/$PUDU_CHECKSUMS_FILE"

bash "$ROOT/scripts/package-sidecars.sh"
tar -C "$ROOT/dist" -czf "$RELEASE_ROOT/$PUDU_LINUX_ARCHIVE" "$PUDU_LINUX_PACKAGE"
cp "$ROOT/packaging/$PUDU_MANIFEST_FILE" "$RELEASE_ROOT/$PUDU_MANIFEST_FILE"

(
  cd "$RELEASE_ROOT"
  sha256sum "$PUDU_MANIFEST_FILE" "$PUDU_LINUX_ARCHIVE" > "$PUDU_CHECKSUMS_FILE"
)

echo "Linux release artifacts: $RELEASE_ROOT"
