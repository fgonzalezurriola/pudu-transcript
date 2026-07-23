#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

[[ "$PUDU_PRODUCT_SLUG" == "pudu-transcript" ]]
[[ "$PUDU_RELEASE_ARCH" == "x86_64" ]]
[[ "$PUDU_LINUX_PACKAGE" == "pudu-transcript-x86_64-linux" ]]
[[ "$PUDU_WINDOWS_PACKAGE" == "pudu-transcript-x86_64-windows" ]]
[[ "$PUDU_LINUX_ARCHIVE" == "$PUDU_LINUX_PACKAGE.tar.gz" ]]
[[ "$PUDU_WINDOWS_ARCHIVE" == "$PUDU_WINDOWS_PACKAGE.zip" ]]
[[ "$PUDU_LINUX_BINARY" == "pudu-transcript" ]]
[[ "$PUDU_WINDOWS_BINARY" == "pudu-transcript.exe" ]]
[[ "$PUDU_MANIFEST_FILE" == "distribution-manifest.sh" ]]
[[ "$PUDU_CHECKSUMS_FILE" == "SHA256SUMS" ]]
