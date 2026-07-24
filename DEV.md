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

## Build the macOS DMG

Run this on macOS. It builds the app and pinned sidecars for the current
architecture, then creates a compressed DMG and a ZIP under `dist/releases/`:

```bash
bash scripts/package-macos.sh
```

Set `MACOS_SIGNING_IDENTITY` to sign the app. Set `APPLE_NOTARY_PROFILE` to
submit the DMG to Apple's notarization service and staple the result.

## Build the Windows package

The Windows app runs natively, while the Colab CLI runs inside an Ubuntu WSL
distribution. Build this on Windows after creating the Linux Colab sidecar:

```powershell
.\scripts\package-windows.ps1
```

The generated ZIP contains `install-windows.ps1`, native `yt-dlp.exe` and Deno,
plus the Linux `colab` sidecar that the installer copies into WSL.

## Build the Linux release archive

```bash
bash scripts/release-linux.sh
```

This builds the application and the pinned Linux sidecars, then writes the
archive and `SHA256SUMS` to `dist/releases/`:

- `pudu-transcript-x86_64-linux.tar.gz`
- `distribution-manifest.sh`
- `SHA256SUMS`

Artifact names are defined once in `packaging/distribution-manifest.sh` and
shared by local packaging, release publishing, and the Linux installer. The
archive contains `pudu-transcript`, `colab`, `yt-dlp`, Deno, and their licenses.

## Publish a release

Push a version tag to start `.github/workflows/release.yml`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions builds the Linux archive, macOS DMGs for Apple Silicon and Intel,
and the Windows ZIP. It verifies the checksums and publishes the complete
release with generated notes.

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
