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

BUILD_ROOT="$ROOT/.sidecar-build"
SOURCE_ROOT="$BUILD_ROOT/sources"
CACHE_ROOT="$ROOT/.sidecar-src/cache"
SIDECAR_ROOT="$ROOT/sidecars/$TARGET_DIR"
DIST_ROOT="$ROOT/dist/$PUDU_LINUX_PACKAGE"
mkdir -p "$SOURCE_ROOT" "$BUILD_ROOT" "$SIDECAR_ROOT" "$DIST_ROOT/libexec"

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
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/write-colab-manifest.py" \
  "$SIDECAR_ROOT/colab" "$SOURCE_ROOT/google-colab-cli"
COLAB_SITE="$("$COLAB_BUILD/venv/bin/python" -c 'import sysconfig; print(sysconfig.get_paths()["purelib"])')"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" python \
  "$COLAB_SITE" "$SIDECAR_ROOT/colab.third-party-licenses"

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

cargo build --manifest-path "$ROOT/Cargo.toml" --release --locked
install -m 755 "$ROOT/target/release/$PUDU_LINUX_BINARY" "$DIST_ROOT/$PUDU_LINUX_BINARY"
install -m 755 "$SIDECAR_ROOT/colab" "$DIST_ROOT/libexec/colab"
install -m 755 "$SIDECAR_ROOT/yt-dlp" "$DIST_ROOT/libexec/yt-dlp"
install -m 755 "$SIDECAR_ROOT/deno" "$DIST_ROOT/libexec/deno"

cp "$SOURCE_ROOT/google-colab-cli/LICENSE" "$DIST_ROOT/COLAB-CLI-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/LICENSE" "$DIST_ROOT/YT-DLP-LICENSE"
cp "$SOURCE_ROOT/yt-dlp/THIRD_PARTY_LICENSES.txt" "$DIST_ROOT/YT-DLP-THIRD-PARTY-LICENSES"
cp "$DENO_BUILD/LICENSE.md" "$DIST_ROOT/DENO-LICENSE"
cp "$SIDECAR_ROOT/colab.third-party-licenses" "$DIST_ROOT/COLAB-CLI-THIRD-PARTY-LICENSES"
cp "$ROOT/LICENSE" "$DIST_ROOT/LICENSE"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" rust "$DIST_ROOT/THIRD-PARTY-LICENSES"
"$COLAB_BUILD/venv/bin/python" "$ROOT/scripts/third-party-notices.py" notice "$DIST_ROOT/NOTICE"

echo "Packaged Pudu Transcript at: $DIST_ROOT"
