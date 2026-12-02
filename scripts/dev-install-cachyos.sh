#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/packaging/distribution-manifest.sh"

if [[ "$(uname -s)" != "Linux" || "$(uname -m)" != "$PUDU_RELEASE_ARCH" ]]; then
    echo "This installer requires an x86_64 Linux host." >&2
    exit 1
fi

INSTALL_LIB="$HOME/.local/lib/$PUDU_PRODUCT_SLUG"
INSTALL_BIN="$HOME/.local/bin"
INSTALL_APPS="$HOME/.local/share/applications"

echo "Building Pudu Transcript..."
DIST_ROOT=""
if bash "$ROOT/scripts/package-sidecars.sh"; then
    DIST_ROOT="$ROOT/dist/$PUDU_LINUX_PACKAGE"
    echo "Full distribution built (binary + sidecars)."
else
    echo "Sidecar build failed. Building binary only..." >&2
    echo "Sidecars will be resolved from PATH at runtime." >&2
    cargo build --manifest-path "$ROOT/Cargo.toml" --release
    STAGING="$ROOT/dist/$PUDU_LINUX_PACKAGE"
    mkdir -p "$STAGING/libexec"
    cp "$ROOT/target/release/$PUDU_LINUX_BINARY" "$STAGING/$PUDU_LINUX_BINARY"
    DIST_ROOT="$STAGING"
fi

echo "Installing to $INSTALL_LIB..."
mkdir -p "$INSTALL_LIB/libexec" "$INSTALL_BIN" "$INSTALL_APPS"

install -m 755 "$DIST_ROOT/$PUDU_LINUX_BINARY" "$INSTALL_LIB/$PUDU_LINUX_BINARY"

SIDECARS_INSTALLED=0
for sidecar in $PUDU_LINUX_SIDECARS; do
    if [[ -f "$DIST_ROOT/libexec/$sidecar" ]]; then
        install -m 755 "$DIST_ROOT/libexec/$sidecar" "$INSTALL_LIB/libexec/$sidecar"
        SIDECARS_INSTALLED=1
    fi
done

install -m 644 "$ROOT/logo.png" "$INSTALL_LIB/logo.png"
for license_file in COLAB-CLI-LICENSE YT-DLP-LICENSE YT-DLP-THIRD-PARTY-LICENSES DENO-LICENSE \
    LICENSE NOTICE THIRD-PARTY-LICENSES COLAB-CLI-THIRD-PARTY-LICENSES; do
    if [[ -f "$DIST_ROOT/$license_file" ]]; then
        install -m 644 "$DIST_ROOT/$license_file" "$INSTALL_LIB/$license_file"
    fi
done

cat > "$INSTALL_BIN/$PUDU_LINUX_BINARY" <<EOF
#!/bin/sh
exec "$INSTALL_LIB/$PUDU_LINUX_BINARY" "\$@"
EOF
chmod 755 "$INSTALL_BIN/$PUDU_LINUX_BINARY"

cat > "$INSTALL_APPS/$PUDU_LINUX_BINARY.desktop" <<EOF
[Desktop Entry]
Name=Pudu Transcript
Comment=Transcribe audio and video using Google Colab GPU
Exec=$INSTALL_BIN/$PUDU_LINUX_BINARY
Icon=$INSTALL_LIB/logo.png
Terminal=false
Type=Application
Categories=AudioVideo;Audio;Recorder;
StartupNotify=true
StartupWMClass=pudu-transcript
EOF

echo ""
echo "Installation complete."
echo ""
if ! echo ":${PATH:-}:" | grep -q ":$INSTALL_BIN:"; then
    echo "Add $INSTALL_BIN to PATH to run pudu-transcript from the terminal."
fi
if [[ "$SIDECARS_INSTALLED" -eq 1 ]]; then
    echo "Authenticate Colab once before the first transcription:"
    echo "  $INSTALL_LIB/libexec/colab whoami"
else
    echo "Authenticate Colab once before the first transcription:"
    echo "  colab whoami"
fi
