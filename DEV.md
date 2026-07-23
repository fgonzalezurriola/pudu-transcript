# Development

## Run locally

```bash
cargo run
```

Development builds use bundled sidecars when available. Otherwise, the app
looks for `colab`, `yt-dlp`, and `deno` on `PATH`.

Authenticate the Colab CLI once:

```bash
colab whoami
```

Open the printed URL and paste the authorization code back into the terminal.
The `colab auth` command is different. It authenticates inside an already
running virtual machine.

## Build the Linux distribution

```bash
scripts/package-sidecars.sh
```

This checks out the pinned sidecar revisions from `sidecars.lock`, builds the
Colab CLI and yt-dlp executables, downloads the pinned Deno runtime, and stages
the portable distribution under `dist/sonda-x86_64-linux`.

The packaged distribution contains the app and its sidecars under `libexec`.
The app resolves tools in this order:

1. `SONDA_COLAB_PATH`, `SONDA_YT_DLP_PATH`, or `SONDA_DENO_PATH`.
2. The distribution's adjacent `libexec` directory.
3. Development sidecars under `sidecars/<architecture>-linux`.
4. The user's `PATH`.

## Build release archives

Install the Windows cross-compilation helper once:

```bash
cargo install --locked cargo-xwin
```

Build both x86_64 release archives:

```bash
bash scripts/release-binaries.sh --all
```

Build one platform only with `--linux` or `--windows`. The archives and
`SHA256SUMS` are written to `dist/releases/`:

- `sonda-x86_64-linux.tar.gz`
- `sonda-x86_64-windows.zip`
- `SHA256SUMS`

The Windows build targets `x86_64-pc-windows-msvc`. The Linux build targets
`x86_64-unknown-linux-gnu`.

## Publish a release

Push a version tag to start `.github/workflows/release.yml`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions builds both archives, verifies `SHA256SUMS`, and publishes the
GitHub release with generated notes.

The Linux installer always downloads the latest release:

```bash
export GH_TOKEN="$(gh auth token)"
curl -fsSL -H "Authorization: Bearer $GH_TOKEN" https://raw.githubusercontent.com/fgonzalezurriola/pudu-transcript/master/install.sh | sh
```

The token is also passed to the installer so it can download private release
assets.

Set `PUDU_VERSION` to install a specific tag or `PUDU_INSTALL_DIR` to choose a
different destination. The default command is `pudu-transcript` under
`~/.local/bin`.

## Local release build

```bash
cargo build --release
```

The unbundled executable is
`target/release/colab-transcriber-prototype`. The portable Linux entry point
is `dist/sonda-x86_64-linux/sonda`.

## Runtime behavior

For URL sources, yt-dlp downloads one non-live item into a temporary folder.
The app disables playlists and live streams, caps known-duration media at six
hours, passes URLs without a shell, and removes downloaded media after use.

Each job allocates a disposable named T4 runtime, uploads the media to `/content`,
runs a Spanish Whisper transcription, downloads the `.txt` output, and releases
the runtime. Temporary media is removed after successful and failed jobs.

Only download content you are authorized to access.
