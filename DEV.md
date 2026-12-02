# Development

## Run locally

The desktop app uses [GPUI](https://www.gpui.rs/) and
[GPUI Component](https://longbridge.github.io/gpui-component/). On Linux it
needs the xkbcommon, xcb, Wayland, fontconfig, and FreeType development files,
plus a Vulkan driver to draw the window:

```bash
# Arch Linux and CachyOS
sudo pacman -S --needed libxkbcommon libxkbcommon-x11 libxcb wayland fontconfig freetype2 vulkan-icd-loader
# Debian and Ubuntu
sudo apt-get install libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libwayland-dev libfontconfig-dev libfreetype-dev
```

```bash
cargo run
cargo run -- entrevista.mp3 clase.mp4   # open the app with files queued
```

Set `PUDU_TRANSCRIPT_THEME=light` or `dark` to override the system appearance.
The interface starts in Spanish when `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, or
`LANG` names a Spanish locale, and in English otherwise; the EN/ES switch in the
title bar changes it while the app runs.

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

Every package also carries its license notices: `LICENSE`, `NOTICE` (each
bundled program, its license and the revision its source comes from),
`THIRD-PARTY-LICENSES` (the Rust crates linked into the app, from
`cargo metadata` for the package's target), `COLAB-CLI-THIRD-PARTY-LICENSES`
(the Python packages frozen into `colab`), and the upstream license files of
the Colab CLI, yt-dlp and Deno. `scripts/third-party-notices.py` writes the
generated ones. The yt-dlp executables include GPLv3+ code, so `NOTICE` points
to the exact yt-dlp revision for its source. The Windows package reuses the
Colab notices written by the Linux build, next to its `colab` sidecar.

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

The release profile compiles GPUI's DirectX shaders with `fxc.exe` from the
Windows SDK. The build finds it on `PATH`, at `GPUI_FXC_PATH`, or in the
default SDK 10.0.26100.0 folder. On macOS it compiles the Metal shaders with
Xcode's `metal` tool.

Each Windows ZIP contains `build-info.json` with component identities and file
hashes. The builder verifies both the staged directory and the extracted ZIP;
the installer verifies those hashes before copying anything into the app or WSL.
These checks detect mismatched inputs and corruption. They do not promise
byte-identical builds across different OS images or Rust toolchains.

`cargo xwin check --target x86_64-pc-windows-msvc` type-checks the Windows
build from Linux. A cross-compiled release executable also needs `fxc.exe`,
which xwin does not provide. Build the executable on Windows and package it on
Linux with PowerShell:

```bash
pwsh -NoProfile -File scripts/package-windows.ps1 -ApplicationBinaryPath path/to/pudu-transcript.exe
```

Run the packaging tests without installing WSL or authenticating:

```powershell
./scripts/tests/test-windows-setup.ps1
./scripts/tests/test-windows-package.ps1
```

The package tests mock WSL and Windows shortcut APIs. A complete transcription
on a real Windows machine remains a separate validation.

The `Desktop checks` workflow also builds the release app on Windows and
macOS, opens its window, and uploads a screenshot
(`scripts/tests/smoke-desktop.ps1` and `scripts/tests/smoke-desktop.sh`).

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

The release profile optimizes for size with full LTO and strips symbols. In
paired launches it started and switched views as fast as `opt-level = 3`, at
under half the executable size. See
[experiments/gpui/README.md](experiments/gpui/README.md) for the comparison and
for the Dioxus benchmark that led to GPUI.

## Runtime behavior

Links are resolved before a run with `yt-dlp --flat-playlist`. A playlist
link becomes one queue item per video, up to 200; a video link inside a
playlist stays one video. Private and deleted entries are marked before the
run. For each item, yt-dlp downloads one non-live video into a temporary
folder. The app caps known-duration media at six hours, passes URLs without a
shell, and removes downloaded media after use.

A queue allocates one disposable named T4 runtime and installs Whisper once.
The model stays loaded in the Jupyter kernel between items. Each item uploads
its media to `/content`, runs Whisper in the chosen language, downloads the
`.txt` output, and removes its remote input. The next item downloads while the
current one transcribes. A failed item does not stop the queue; a runtime
failure fails the items still waiting. After a failed transcription the kernel
restarts before the next item. The runtime is released when the queue ends.

Only download content you are authorized to access.

## Cancellation and output safety

Each external job process has a deadline and a cancellation token. Cancelling
or closing the main window stops ongoing work, then attempts runtime cleanup
with a separate 90-second budget. Allocation can run for up to 21 minutes
before cancellation takes effect so the CLI can save the named session.
The Colab CLI gets 300 seconds per request and one retry after a 10-second
backoff; before retrying, it checks whether the first request was assigned.
Colab can hold an assign request for minutes and answer once a T4 is ready,
so a shorter timeout gives up on runtimes that are assigned later. The request
and backoff budget is 1,210 seconds, plus 50 seconds for the process to finish.
Closing the window during a run keeps it open until the runtime is released,
then closes it. A cleanup failure keeps it open with the command for releasing
the runtime manually. An OS kill or power loss cannot run this cleanup.

Transcription gets three times the model's estimated processing time plus ten
minutes, with an eight-hour fallback when duration is unavailable. Downloads
land in a temporary file next to the destination, then publish exclusively.
A destination created during processing receives a new numeric suffix rather
than being overwritten. URL titles keep dots in the original filename.

## Live Colab checks

Colab T4s are scarce and every allocation spends the account's GPU quota, so
the automated checks never take one: the Rust tests use a fake `colab`, CI
uses none, and `experiments/gpui/ui_review.py` runs only its offline
scenarios unless `live-colab` is named.

Before a release, use at most two live allocations:

1. One `ui_review.py ... live-colab --audio <recording>` run, which queues a
   local recording and a link on one runtime with *Detect automatically*.
2. Only if the CLI or the Colab adapter changed, one
   `pudu-transcript transcribe --json <file> <file>` run.

Run them one at a time. Do not retry a failed allocation in a loop: run
`colab sessions` first, release any session left behind, and record the
attempt in `.scratch/colab-gpu-allocation/`. Use the fakes for everything
else, including failures, cancellation and closing the window.
