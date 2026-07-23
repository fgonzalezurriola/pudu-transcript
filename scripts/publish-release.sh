#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

TAG="${1:?Usage: scripts/publish-release.sh <tag>}"
DIST_ROOT="$ROOT/dist/releases"

assets=(
  "$DIST_ROOT/$PUDU_LINUX_ARCHIVE"
  "$DIST_ROOT/$PUDU_WINDOWS_ARCHIVE"
  "$DIST_ROOT/$PUDU_MANIFEST_FILE"
  "$DIST_ROOT/$PUDU_CHECKSUMS_FILE"
)

for asset in "${assets[@]}"; do
  [[ -f "$asset" ]] || {
    echo "Missing release asset: $asset" >&2
    exit 1
  }
done

gh release create "$TAG" "${assets[@]}" \
  --title "Pudu Transcript $TAG" \
  --generate-notes \
  --verify-tag
