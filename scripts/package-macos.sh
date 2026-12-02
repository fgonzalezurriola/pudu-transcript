#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/sidecars.lock"
source "$ROOT/packaging/distribution-manifest.sh"

[[ "$(uname -s)" == "Darwin" ]] || {
  echo "This package builder requires macOS." >&2
  exit 1
}

ARCH="$(uname -m)"
case "$ARCH" in
  arm64)
    DENO_ASSET="deno-aarch64-apple-darwin.zip"
    DENO_SHA256="$DENO_AARCH64_MACOS_SHA256"
    ;;
  x86_64)
    DENO_ASSET="deno-x86_64-apple-darwin.zip"
    DENO_SHA256="$DENO_X86_64_MACOS_SHA256"
    ;;
  *)
    echo "Unsupported macOS architecture: $ARCH" >&2
    exit 1
    ;;
esac

TARGET_DIR="${ARCH}-macos"
BUILD_ROOT="$ROOT/.sidecar-build"
SOURCE_ROOT="$BUILD_ROOT/sources"
CACHE_ROOT="$ROOT/.sidecar-src/cache"
SIDECAR_ROOT="$ROOT/sidecars/$TARGET_DIR"
DIST_ROOT="$ROOT/dist/pudu-transcript-$TARGET_DIR"
RELEASE_ROOT="$ROOT/dist/releases"
APP_NAME="Pudu Transcript.app"
APP_ROOT="$DIST_ROOT/$APP_NAME"
rm -rf "$DIST_ROOT"
mkdir -p "$SOURCE_ROOT" "$BUILD_ROOT" "$SIDECAR_ROOT" \
  "$APP_ROOT/Contents/MacOS/libexec" "$APP_ROOT/Contents/Resources"

checkout() {
  local url="$1" directory="$2" commit="$3"
  local cache="$CACHE_ROOT/$(basename "$directory")"
  mkdir -p "$CACHE_ROOT"
  if [[ ! -d "$cache/.git" ]]; then
    git clone --filter=blob:none --no-checkout "$url" "$cache"
  fi
  git -C "$cache" fetch --depth 1 origin "$commit"
  # Export the pinned Git object. Existing developer checkouts and generated
  # version-file edits cannot leak into a distribution build.
  rm -rf "$directory"
  mkdir -p "$directory"
  git -C "$cache" archive "$commit" | tar -x -C "$directory"
  printf '%s\n' "$commit" > "$directory/.pudu-source-commit"
}

checkout https://github.com/googlecolab/google-colab-cli.git \
  "$SOURCE_ROOT/google-colab-cli" "$COLAB_CLI_COMMIT"
checkout https://github.com/yt-dlp/yt-dlp.git \
  "$SOURCE_ROOT/yt-dlp" "$YT_DLP_COMMIT"

COLAB_BUILD="$BUILD_ROOT/colab"
rm -rf "$COLAB_BUILD"
uv venv "$COLAB_BUILD/venv" --python "$PYTHON_BUILD_VERSION"
SETUPTOOLS_SCM_PRETEND_VERSION="$COLAB_BUILD_VERSION" \
UV_PROJECT_ENVIRONMENT="$COLAB_BUILD/venv" \
  uv sync --project "$SOURCE_ROOT/google-colab-cli" --frozen --no-dev
uv pip install --python "$COLAB_BUILD/venv/bin/python" --require-hashes -r "$ROOT/packaging/pyinstaller-requirements.txt"
"$COLAB_BUILD/venv/bin/python" -m PyInstaller \
  --noconfirm --clean --onefile --name colab \
  --collect-all colab_cli \
  --distpath "$COLAB_BUILD/dist" \
  --workpath "$COLAB_BUILD/work" \
  --specpath "$COLAB_BUILD" \
  "$ROOT/packaging/colab_entry.py"
install -m 755 "$COLAB_BUILD/dist/colab" "$SIDECAR_ROOT/colab"
COLAB_SITE="$("$COLAB_BUILD/venv/bin/python" -c 'import sysconfig; print(sysconfig.get_paths()["purelib"])')"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" python \
  "$COLAB_SITE" "$COLAB_BUILD/third-party-licenses"

YT_BUILD="$BUILD_ROOT/yt-dlp"
rm -rf "$YT_BUILD"
uv venv "$YT_BUILD/venv" --python "$PYTHON_BUILD_VERSION"
UV_PROJECT_ENVIRONMENT="$YT_BUILD/venv" \
  uv sync --project "$SOURCE_ROOT/yt-dlp" --frozen --no-dev --extra default
uv pip install --python "$YT_BUILD/venv/bin/python" --require-hashes -r "$ROOT/packaging/pyinstaller-requirements.txt"
(
  cd "$SOURCE_ROOT/yt-dlp"
  "$YT_BUILD/venv/bin/python" devscripts/update-version.py \
    "$YT_DLP_VERSION" --channel master --origin yt-dlp/yt-dlp
  "$YT_BUILD/venv/bin/python" devscripts/make_lazy_extractors.py
  "$YT_BUILD/venv/bin/python" -m bundle.pyinstaller \
    --noconfirm --clean --onefile \
    --distpath "$YT_BUILD/dist" \
    --workpath "$YT_BUILD/work"
)
YT_BINARY="$(find "$YT_BUILD/dist" -maxdepth 1 -type f -perm -111 | head -1)"
[[ -n "$YT_BINARY" ]] || { echo "yt-dlp build produced no executable" >&2; exit 1; }
install -m 755 "$YT_BINARY" "$SIDECAR_ROOT/yt-dlp"

DENO_BUILD="$BUILD_ROOT/deno"
rm -rf "$DENO_BUILD"
mkdir -p "$DENO_BUILD"
curl -fL "https://github.com/denoland/deno/releases/download/v$DENO_VERSION/$DENO_ASSET" \
  -o "$DENO_BUILD/$DENO_ASSET"
echo "$DENO_SHA256  $DENO_BUILD/$DENO_ASSET" | shasum -a 256 --check
ditto -x -k "$DENO_BUILD/$DENO_ASSET" "$DENO_BUILD"
install -m 755 "$DENO_BUILD/deno" "$SIDECAR_ROOT/deno"
curl -fL "https://raw.githubusercontent.com/denoland/deno/v$DENO_VERSION/LICENSE.md" \
  -o "$DENO_BUILD/LICENSE.md"

cargo build --release --locked
install -m 755 "$ROOT/target/release/$PUDU_MACOS_BINARY" \
  "$APP_ROOT/Contents/MacOS/pudu-transcript"
install -m 755 "$SIDECAR_ROOT/colab" "$APP_ROOT/Contents/MacOS/libexec/colab"
install -m 755 "$SIDECAR_ROOT/yt-dlp" "$APP_ROOT/Contents/MacOS/libexec/yt-dlp"
install -m 755 "$SIDECAR_ROOT/deno" "$APP_ROOT/Contents/MacOS/libexec/deno"
cp "$ROOT/packaging/macos/Info.plist" "$APP_ROOT/Contents/Info.plist"
cp "$SOURCE_ROOT/google-colab-cli/LICENSE" "$APP_ROOT/Contents/Resources/COLAB-CLI-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/LICENSE" "$APP_ROOT/Contents/Resources/YT-DLP-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/THIRD_PARTY_LICENSES.txt" \
  "$APP_ROOT/Contents/Resources/YT-DLP-THIRD-PARTY-LICENSES"
cp "$DENO_BUILD/LICENSE.md" "$APP_ROOT/Contents/Resources/DENO-LICENSE"
cp "$COLAB_BUILD/third-party-licenses" \
  "$APP_ROOT/Contents/Resources/COLAB-CLI-THIRD-PARTY-LICENSES"
cp "$ROOT/LICENSE" "$APP_ROOT/Contents/Resources/LICENSE"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" rust \
  "$APP_ROOT/Contents/Resources/THIRD-PARTY-LICENSES"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" notice "$APP_ROOT/Contents/Resources/NOTICE"

if [[ -n "${MACOS_SIGNING_IDENTITY:-}" ]]; then
  codesign --deep --force --options runtime \
    --sign "$MACOS_SIGNING_IDENTITY" "$APP_ROOT"
fi

mkdir -p "$RELEASE_ROOT"
DMG="$RELEASE_ROOT/pudu-transcript-$TARGET_DIR.dmg"
ZIP="$RELEASE_ROOT/pudu-transcript-$TARGET_DIR.zip"
rm -f "$DMG" "$ZIP"
ditto -c -k --sequesterRsrc --keepParent "$APP_ROOT" "$ZIP"
hdiutil create -volname "Pudu Transcript" -srcfolder "$APP_ROOT" \
  -ov -format UDZO "$DMG" >/dev/null

if [[ -n "${APPLE_NOTARY_PROFILE:-}" ]]; then
  xcrun notarytool submit "$DMG" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
  xcrun stapler staple "$DMG"
fi

(
  cd "$RELEASE_ROOT"
  shasum -a 256 "$(basename "$DMG")" "$(basename "$ZIP")" > "SHA256SUMS-macos-$ARCH"
)
echo "macOS artifacts: $DMG and $ZIP"
