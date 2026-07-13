# Sonda — Colab transcription prototype

Throwaway Dioxus desktop prototype answering: **what should a one-click, headless
Colab transcription workflow look and feel like?** It accepts a local media file
or one public video/audio URL. Three structurally different
views are switchable with the bottom bar, the left/right arrow keys, or
`?variant=A`, `?variant=B`, and `?variant=C` while the app is running.

The workflow skips Drive and the notebook entirely:

1. For a URL, use yt-dlp to download one non-live item into a temporary folder.
2. Allocate a disposable named T4 runtime.
3. Upload the selected media directly to `/content`.
4. Install `openai-whisper` and execute a generated Spanish transcription job.
5. Download the `.txt` beside local media or into `~/Downloads` for URLs.
6. Stop the runtime and delete temporary media, including after failures.

## Run

```bash
cargo run
```

Development builds use bundled sidecars when present, then fall back to
`colab`, `yt-dlp`, and `deno` on `PATH`. `colab whoami` performs the one-time
CLI sign-in: open the URL it prints, then
paste the authorization code back into the terminal. (`colab auth` is a
different command that authenticates inside an already-running VM.) Subsequent
jobs are headless and do not need a Colab tab to remain open.

## Package a portable Linux distribution

```bash
scripts/package-sidecars.sh
dist/sonda-x86_64-linux/libexec/colab whoami
dist/sonda-x86_64-linux/sonda
```

The packaging script checks out the pinned revisions in `sidecars.lock`, builds
standalone Colab CLI and yt-dlp executables, downloads and verifies the pinned
Deno runtime required by current YouTube extraction, compiles Sonda, and stages
everything under `dist/sonda-x86_64-linux`. Upstream checkouts, intermediate
builds, sidecar binaries, and distributions are deliberately excluded by
`.gitignore`.

At runtime Sonda resolves tools in this order:

1. `SONDA_COLAB_PATH`, `SONDA_YT_DLP_PATH`, or `SONDA_DENO_PATH`.
2. The distribution's adjacent `libexec` directory.
3. Development sidecars under `sidecars/<architecture>-linux`.
4. The user's `PATH`.

URL ingestion ignores user yt-dlp configuration, disables playlists and live
streams, caps known-duration media at six hours, passes URLs without a shell,
and removes downloaded media after it has been processed. Only download content
you are authorized to access.

## Build for this Linux machine

```bash
cargo build --release
```

The unbundled executable is `target/release/colab-transcriber-prototype`. The
portable distribution entry point is `dist/sonda-x86_64-linux/sonda`.

This is intentionally prototype code: in-memory state, no persistence, and no
production guarantees. The visual switcher is excluded from release builds.
