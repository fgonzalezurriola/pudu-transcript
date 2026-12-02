#!/bin/sh
set -eu

REPOSITORY="${PUDU_REPOSITORY:-fgonzalezurriola/pudu-transcript}"
VERSION="${PUDU_VERSION:-latest}"
INSTALL_DIR="${PUDU_INSTALL_DIR:-${HOME:-}/.local/bin}"
BOOTSTRAP_MANIFEST_FILE="distribution-manifest.sh"
BOOTSTRAP_CHECKSUMS_FILE="SHA256SUMS"

if [ -z "${HOME:-}" ] && [ -z "${PUDU_INSTALL_DIR:-}" ]; then
    echo "HOME is not set. Set PUDU_INSTALL_DIR to choose an install directory." >&2
    exit 1
fi

case "$(uname -m)" in
    x86_64) ;;
    *)
        echo "Unsupported architecture: $(uname -m). Only x86_64 Linux is supported." >&2
        exit 1
        ;;
esac

if [ "$VERSION" = "latest" ]; then
    DOWNLOAD_BASE="https://github.com/$REPOSITORY/releases/latest/download"
else
    DOWNLOAD_BASE="https://github.com/$REPOSITORY/releases/download/$VERSION"
fi

TEMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/pudu-transcript-install.XXXXXX")"
cleanup() {
    rm -rf "$TEMP_DIR"
}
trap cleanup EXIT INT TERM

download() {
    download_url="$1"
    download_output="$2"
    curl -fsSL --retry 3 "$download_url" -o "$download_output"
}

echo "Downloading Pudu Transcript $VERSION..."
download "$DOWNLOAD_BASE/$BOOTSTRAP_MANIFEST_FILE" "$TEMP_DIR/$BOOTSTRAP_MANIFEST_FILE"
download "$DOWNLOAD_BASE/$BOOTSTRAP_CHECKSUMS_FILE" "$TEMP_DIR/$BOOTSTRAP_CHECKSUMS_FILE"

EXPECTED_MANIFEST="$(awk -v asset="$BOOTSTRAP_MANIFEST_FILE" '$2 == asset { print $1 }' "$TEMP_DIR/$BOOTSTRAP_CHECKSUMS_FILE")"
ACTUAL_MANIFEST="$(sha256sum "$TEMP_DIR/$BOOTSTRAP_MANIFEST_FILE" | awk '{ print $1 }')"
if [ -z "$EXPECTED_MANIFEST" ] || [ "$ACTUAL_MANIFEST" != "$EXPECTED_MANIFEST" ]; then
    echo "Checksum verification failed for $BOOTSTRAP_MANIFEST_FILE." >&2
    exit 1
fi

. "$TEMP_DIR/$BOOTSTRAP_MANIFEST_FILE"
download "$DOWNLOAD_BASE/$PUDU_LINUX_ARCHIVE" "$TEMP_DIR/$PUDU_LINUX_ARCHIVE"

if [ "$PUDU_MANIFEST_FILE" != "$BOOTSTRAP_MANIFEST_FILE" ] || \
   [ "$PUDU_CHECKSUMS_FILE" != "$BOOTSTRAP_CHECKSUMS_FILE" ]; then
    echo "The distribution manifest changed its bootstrap filenames." >&2
    exit 1
fi

verify_checksum() {
    checksum_file="$1"
    expected="$(awk -v asset="$checksum_file" '$2 == asset { print $1 }' "$TEMP_DIR/$PUDU_CHECKSUMS_FILE")"
    if [ -z "$expected" ]; then
        echo "Checksum for $checksum_file was not found." >&2
        exit 1
    fi

    actual="$(sha256sum "$TEMP_DIR/$checksum_file" | awk '{ print $1 }')"
    if [ "$actual" != "$expected" ]; then
        echo "Checksum verification failed for $checksum_file." >&2
        exit 1
    fi
}

verify_checksum "$PUDU_LINUX_ARCHIVE"

tar -xzf "$TEMP_DIR/$PUDU_LINUX_ARCHIVE" -C "$TEMP_DIR"
PACKAGE_DIR="$TEMP_DIR/$PUDU_LINUX_PACKAGE"
mkdir -p "$INSTALL_DIR"
install -m 755 \
    "$PACKAGE_DIR/$PUDU_LINUX_BINARY" \
    "$INSTALL_DIR/$PUDU_LINUX_BINARY"
mkdir -p "$INSTALL_DIR/libexec"
for sidecar in $PUDU_LINUX_SIDECARS; do
    install -m 755 \
        "$PACKAGE_DIR/libexec/$sidecar" \
        "$INSTALL_DIR/libexec/$sidecar"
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
    install -m 644 "$PACKAGE_DIR/$license_file" "$INSTALL_DIR/$license_file"
done

echo "Installed Pudu Transcript to $INSTALL_DIR/$PUDU_LINUX_BINARY"
case ":${PATH:-}:" in
    *:"$INSTALL_DIR":*) ;;
    *) echo "Add $INSTALL_DIR to PATH to run $PUDU_LINUX_BINARY." ;;
esac
