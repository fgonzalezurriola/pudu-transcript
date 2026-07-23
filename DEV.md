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
the portable distribution under `dist/pudu-transcript-x86_64-linux`.

The packaged distribution contains the app and its sidecars under `libexec`.
The app resolves tools in this order:

1. `PUDU_TRANSCRIPT_COLAB_PATH`, `PUDU_TRANSCRIPT_YT_DLP_PATH`, or
   `PUDU_TRANSCRIPT_DENO_PATH`.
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

- `pudu-transcript-x86_64-linux.tar.gz`
- `pudu-transcript-x86_64-windows.zip`
- `distribution-manifest.sh`
- `SHA256SUMS`

Artifact names are defined once in `packaging/distribution-manifest.sh` and
shared by local packaging, release publishing, and the Linux installer.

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
curl -fsSL https://raw.githubusercontent.com/fgonzalezurriola/pudu-transcript/master/install.sh | sh
```

Set `PUDU_VERSION` to install a specific tag or `PUDU_INSTALL_DIR` to choose a
different destination. The default command is `pudu-transcript` under
`~/.local/bin`.

## Local release build

```bash
cargo build --release
```

The unbundled executable is `target/release/pudu-transcript`. The portable
Linux entry point is `dist/pudu-transcript-x86_64-linux/pudu-transcript`.

## Runtime behavior

For URL sources, yt-dlp downloads one non-live item into a temporary folder.
The app disables playlists and live streams, caps known-duration media at six
hours, passes URLs without a shell, and removes downloaded media after use.

Each job allocates a disposable named T4 runtime, uploads the media to `/content`,
runs a Spanish Whisper transcription, downloads the `.txt` output, and releases
the runtime. Temporary media is removed after successful and failed jobs.

Only download content you are authorized to access.
