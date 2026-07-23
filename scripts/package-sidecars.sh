#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$ROOT/sidecars.lock"
source "$ROOT/packaging/distribution-manifest.sh"

ARCH="$(uname -m)"
if [[ "$(uname -s)" != "Linux" ]]; then
  echo "This sidecar package currently supports Linux only." >&2
  exit 1
fi

case "$ARCH" in
  x86_64)
    TARGET_DIR="x86_64-linux"
    DENO_ASSET="deno-x86_64-unknown-linux-gnu.zip"
    DENO_SHA256="$DENO_X86_64_SHA256"
    ;;
  *) echo "Unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
esac

SOURCE_ROOT="$ROOT/.sidecar-src"
BUILD_ROOT="$ROOT/.sidecar-build"
SIDECAR_ROOT="$ROOT/sidecars/$TARGET_DIR"
DIST_ROOT="$ROOT/dist/$PUDU_LINUX_PACKAGE"
mkdir -p "$SOURCE_ROOT" "$BUILD_ROOT" "$SIDECAR_ROOT" "$DIST_ROOT/libexec"

checkout() {
  local url="$1" directory="$2" commit="$3"
  if [[ ! -d "$directory/.git" ]]; then
    git clone --filter=blob:none "$url" "$directory"
  fi
  git -C "$directory" fetch --depth 1 origin "$commit"
  git -C "$directory" checkout --detach "$commit"
}

checkout https://github.com/googlecolab/google-colab-cli.git \
  "$SOURCE_ROOT/google-colab-cli" "$COLAB_CLI_COMMIT"
checkout https://github.com/yt-dlp/yt-dlp.git \
  "$SOURCE_ROOT/yt-dlp" "$YT_DLP_COMMIT"

COLAB_BUILD="$BUILD_ROOT/colab"
rm -rf "$COLAB_BUILD"
uv venv "$COLAB_BUILD/venv" --python 3.12
UV_PROJECT_ENVIRONMENT="$COLAB_BUILD/venv" \
  uv sync --project "$SOURCE_ROOT/google-colab-cli" --frozen --no-dev
uv pip install --python "$COLAB_BUILD/venv/bin/python" pyinstaller
"$COLAB_BUILD/venv/bin/python" -m PyInstaller \
  --noconfirm --clean --onefile --name colab \
  --collect-all colab_cli \
  --distpath "$COLAB_BUILD/dist" \
  --workpath "$COLAB_BUILD/work" \
  --specpath "$COLAB_BUILD" \
  "$ROOT/packaging/colab_entry.py"
install -m 755 "$COLAB_BUILD/dist/colab" "$SIDECAR_ROOT/colab"

YT_BUILD="$BUILD_ROOT/yt-dlp"
rm -rf "$YT_BUILD"
uv venv "$YT_BUILD/venv" --python 3.12
UV_PROJECT_ENVIRONMENT="$YT_BUILD/venv" \
  uv sync --project "$SOURCE_ROOT/yt-dlp" --frozen --no-dev --extra default
uv pip install --python "$YT_BUILD/venv/bin/python" pyinstaller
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
install -m 755 "$YT_BUILD/dist/yt-dlp_linux" "$SIDECAR_ROOT/yt-dlp"

DENO_BUILD="$BUILD_ROOT/deno"
rm -rf "$DENO_BUILD"
mkdir -p "$DENO_BUILD"
curl -fL \
  "https://github.com/denoland/deno/releases/download/v$DENO_VERSION/$DENO_ASSET" \
  -o "$DENO_BUILD/$DENO_ASSET"
echo "$DENO_SHA256  $DENO_BUILD/$DENO_ASSET" | sha256sum --check
bsdtar -xf "$DENO_BUILD/$DENO_ASSET" -C "$DENO_BUILD"
install -m 755 "$DENO_BUILD/deno" "$SIDECAR_ROOT/deno"
curl -fL "https://raw.githubusercontent.com/denoland/deno/v$DENO_VERSION/LICENSE.md" \
  -o "$DENO_BUILD/LICENSE.md"

cargo build --manifest-path "$ROOT/Cargo.toml" --release
install -m 755 "$ROOT/target/release/$PUDU_LINUX_BINARY" "$DIST_ROOT/$PUDU_LINUX_BINARY"
install -m 755 "$SIDECAR_ROOT/colab" "$DIST_ROOT/libexec/colab"
install -m 755 "$SIDECAR_ROOT/yt-dlp" "$DIST_ROOT/libexec/yt-dlp"
install -m 755 "$SIDECAR_ROOT/deno" "$DIST_ROOT/libexec/deno"

cp "$SOURCE_ROOT/google-colab-cli/LICENSE" "$DIST_ROOT/COLAB-CLI-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/LICENSE" "$DIST_ROOT/YT-DLP-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/THIRD_PARTY_LICENSES.txt" "$DIST_ROOT/YT-DLP-THIRD-PARTY-LICENSES"
cp "$DENO_BUILD/LICENSE.md" "$DIST_ROOT/DENO-LICENSE"

echo "Packaged Pudu Transcript at: $DIST_ROOT"
