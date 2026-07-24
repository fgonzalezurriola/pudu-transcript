#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

TAG="${1:?Usage: scripts/publish-release.sh <tag>}"
DIST_ROOT="$ROOT/dist/releases"

shopt -s nullglob
assets=(
  "$DIST_ROOT/$PUDU_MANIFEST_FILE"
  "$DIST_ROOT"/*.tar.gz
  "$DIST_ROOT"/*.dmg
  "$DIST_ROOT"/*.zip
  "$DIST_ROOT"/SHA256SUMS*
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
