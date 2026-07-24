#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

[[ "$PUDU_PRODUCT_SLUG" == "pudu-transcript" ]]
[[ "$PUDU_RELEASE_ARCH" == "x86_64" ]]
[[ "$PUDU_LINUX_PACKAGE" == "pudu-transcript-x86_64-linux" ]]
[[ "$PUDU_LINUX_ARCHIVE" == "$PUDU_LINUX_PACKAGE.tar.gz" ]]
[[ "$PUDU_LINUX_BINARY" == "pudu-transcript" ]]
[[ "$PUDU_LINUX_SIDECARS" == "colab yt-dlp deno" ]]
[[ "$PUDU_MACOS_BINARY" == "pudu-transcript" ]]
[[ "$PUDU_MACOS_SIDECARS" == "colab yt-dlp deno" ]]
[[ "$PUDU_WINDOWS_PACKAGE" == "pudu-transcript-x86_64-windows" ]]
[[ "$PUDU_WINDOWS_ARCHIVE" == "$PUDU_WINDOWS_PACKAGE.zip" ]]
[[ "$PUDU_WINDOWS_BINARY" == "pudu-transcript.exe" ]]
[[ "$PUDU_WINDOWS_SIDECARS" == "colab yt-dlp.exe deno.exe" ]]
[[ "$PUDU_WINDOWS_WSL_DISTRO" == "Ubuntu" ]]
[[ "$PUDU_MANIFEST_FILE" == "distribution-manifest.sh" ]]
[[ "$PUDU_CHECKSUMS_FILE" == "SHA256SUMS" ]]
