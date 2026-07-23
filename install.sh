#!/bin/sh
set -eu

REPOSITORY="${PUDU_REPOSITORY:-fgonzalezurriola/pudu-transcript}"
VERSION="${PUDU_VERSION:-latest}"
INSTALL_DIR="${PUDU_INSTALL_DIR:-${HOME:-}/.local/bin}"
ARCHIVE="sonda-x86_64-linux.tar.gz"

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
    if [ -n "${GH_TOKEN:-}" ]; then
        curl -fsSL --retry 3 -H "Authorization: Bearer $GH_TOKEN" "$download_url" -o "$download_output"
    else
        curl -fsSL --retry 3 "$download_url" -o "$download_output"
    fi
}

echo "Downloading Pudu Transcript $VERSION..."
download "$DOWNLOAD_BASE/$ARCHIVE" "$TEMP_DIR/$ARCHIVE"
download "$DOWNLOAD_BASE/SHA256SUMS" "$TEMP_DIR/SHA256SUMS"

EXPECTED="$(awk -v archive="$ARCHIVE" '$2 == archive { print $1 }' "$TEMP_DIR/SHA256SUMS")"
if [ -z "$EXPECTED" ]; then
    echo "Checksum for $ARCHIVE was not found." >&2
    exit 1
fi

ACTUAL="$(sha256sum "$TEMP_DIR/$ARCHIVE" | awk '{ print $1 }')"
if [ "$ACTUAL" != "$EXPECTED" ]; then
    echo "Checksum verification failed." >&2
    exit 1
fi

tar -xzf "$TEMP_DIR/$ARCHIVE" -C "$TEMP_DIR"
mkdir -p "$INSTALL_DIR"
install -m 755 "$TEMP_DIR/sonda-x86_64-linux/sonda" "$INSTALL_DIR/pudu-transcript"

echo "Installed Pudu Transcript to $INSTALL_DIR/pudu-transcript"
case ":${PATH:-}:" in
    *:"$INSTALL_DIR":*) ;;
    *) echo "Add $INSTALL_DIR to PATH to run pudu-transcript." ;;
esac
