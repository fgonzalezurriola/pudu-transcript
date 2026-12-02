#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

TEST_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/pudu-transcript-installer-test.XXXXXX")"
trap 'rm -rf "$TEST_ROOT"' EXIT

RELEASE_ROOT="$TEST_ROOT/release"
PACKAGE_ROOT="$TEST_ROOT/$PUDU_LINUX_PACKAGE"
FAKE_BIN="$TEST_ROOT/bin"
INSTALL_ROOT="$TEST_ROOT/install"
mkdir -p "$RELEASE_ROOT" "$PACKAGE_ROOT" "$FAKE_BIN"

printf '#!/bin/sh\nprintf "installed\n"\n' > "$PACKAGE_ROOT/$PUDU_LINUX_BINARY"
chmod 755 "$PACKAGE_ROOT/$PUDU_LINUX_BINARY"
mkdir -p "$PACKAGE_ROOT/libexec"
for sidecar in $PUDU_LINUX_SIDECARS; do
    printf '#!/bin/sh\nprintf "%s\\n"\n' "$sidecar" > "$PACKAGE_ROOT/libexec/$sidecar"
    chmod 755 "$PACKAGE_ROOT/libexec/$sidecar"
done
for license_file in \
    COLAB-CLI-LICENSE \
    YT-DLP-LICENSE \
    YT-DLP-THIRD-PARTY-LICENSES \
    DENO-LICENSE \
    LICENSE \
    NOTICE \
    THIRD-PARTY-LICENSES \
    COLAB-CLI-THIRD-PARTY-LICENSES; do
    printf 'license\n' > "$PACKAGE_ROOT/$license_file"
done
tar -C "$TEST_ROOT" -czf "$RELEASE_ROOT/$PUDU_LINUX_ARCHIVE" "$PUDU_LINUX_PACKAGE"
cp "$ROOT/packaging/$PUDU_MANIFEST_FILE" "$RELEASE_ROOT/$PUDU_MANIFEST_FILE"
(
  cd "$RELEASE_ROOT"
  sha256sum "$PUDU_MANIFEST_FILE" "$PUDU_LINUX_ARCHIVE" > "$PUDU_CHECKSUMS_FILE"
)

cat > "$FAKE_BIN/curl" <<'FAKE_CURL'
#!/bin/sh
set -eu

output=""
url=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -o)
            output="$2"
            shift 2
            ;;
        --retry)
            shift 2
            ;;
        -* ) shift ;;
        *)
            url="$1"
            shift
            ;;
    esac
done

cp "$FAKE_RELEASE_ROOT/${url##*/}" "$output"
FAKE_CURL
chmod 755 "$FAKE_BIN/curl"

FAKE_RELEASE_ROOT="$RELEASE_ROOT" \
PUDU_INSTALL_DIR="$INSTALL_ROOT" \
PATH="$FAKE_BIN:$PATH" \
  sh "$ROOT/install.sh"

[[ -x "$INSTALL_ROOT/$PUDU_LINUX_BINARY" ]]
[[ "$("$INSTALL_ROOT/$PUDU_LINUX_BINARY")" == "installed" ]]
for sidecar in $PUDU_LINUX_SIDECARS; do
    [[ -x "$INSTALL_ROOT/libexec/$sidecar" ]]
done
