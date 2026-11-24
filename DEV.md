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

This exports clean copies of the pinned sidecar revisions from `sidecars.lock`, builds the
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
distribution. Build this on Windows after creating the Linux Colab sidecar and
its adjacent `colab.build.json` with `scripts/package-sidecars.sh`:

```powershell
.\scripts\package-windows.ps1
```

The generated ZIP contains `install-windows.ps1`, native `yt-dlp.exe` and Deno,
plus the Linux `colab` sidecar that the installer copies into WSL. Windows uses
an official yt-dlp executable and Deno archive, both checked against hashes in
`sidecars.lock`. Colab's manifest must match the pinned source, interpreter,
PyInstaller version, entry point, dependency lock, and freezer requirements.
`packaging/pyinstaller-requirements.txt` pins the freezer and its dependencies
with hashes for Linux, macOS, and Windows.

Each Windows ZIP contains `build-info.json` with component identities and file
hashes. The builder verifies both the staged directory and the extracted ZIP;
the installer verifies those hashes before copying anything into the app or WSL.
These checks detect mismatched inputs and corruption. They do not promise
byte-identical builds across different OS images or Rust toolchains.

To package a cross-compiled Windows executable on Linux with PowerShell:

```bash
cargo xwin build --release --locked --target x86_64-pc-windows-msvc
pwsh -NoProfile -File scripts/package-windows.ps1 -ApplicationBinaryPath target/x86_64-pc-windows-msvc/release/pudu-transcript.exe
```

Run the packaging tests without installing WSL or authenticating:

```powershell
./scripts/tests/test-windows-setup.ps1
./scripts/tests/test-windows-package.ps1
```

The package tests mock WSL and Windows shortcut APIs. A complete transcription
on a real Windows machine remains a separate validation.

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
runs a Whisper transcription in the chosen language, downloads the `.txt` output, and releases
the runtime. Temporary media is removed after successful and failed jobs.

Only download content you are authorized to access.

## Cancellation and output safety

Each external job process has a deadline and a cancellation token. Cancelling
or closing the main window stops ongoing work, then attempts runtime cleanup
with a separate 90-second budget. Allocation can run for up to 11 minutes
before cancellation takes effect so the CLI can save the named session.
The Colab CLI gets 150 seconds per request and one retry after a 10-second
backoff. The request and backoff budget is 610 seconds, plus 50 seconds
for the process to finish.
Closing hides the window during cleanup; a cleanup failure brings it back with
the runtime name and manual-release instructions. An OS kill or power loss
cannot run this cleanup.

Transcription gets three times the model's estimated processing time plus ten
minutes, with an eight-hour fallback when duration is unavailable. Downloads
land in a temporary file next to the destination, then publish exclusively.
A destination created during processing receives a new numeric suffix rather
than being overwritten. URL titles keep dots in the original filename.
