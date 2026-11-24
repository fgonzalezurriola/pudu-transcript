# Pudu Transcript Domain Context

## Purpose

Pudu Transcript is a desktop application for turning one audio or video source into one plain-text transcript in its spoken language by running OpenAI Whisper on a disposable Google Colab GPU runtime.

The application provides a one-click, headless Colab workflow. The user chooses a source, transcription language, and transcription quality; Pudu Transcript handles source preparation, runtime allocation, upload, transcription, transcript download, and cleanup.

The Rust application is the current source of truth for product behavior. `transcripciones_mi.py` is the historical Colab notebook workflow from which the desktop prototype evolved; it is reference material, not the active execution path.

## Glossary

### Pudu Transcript

The desktop application and user-facing product. Pudu Transcript is implemented with Dioxus and keeps all UI state in memory.

### Command-line interface

The same `pudu-transcript` binary run with a command (`transcribe`, `doctor`, `models`) instead of opening a window. It runs one transcription job per invocation with the same job runner as the desktop app, reports job events as progress text or newline-delimited JSON, and exits with a status code. It is meant for scripts and AI agents; `pudu-transcript --skill` prints the agent skill in `skills/pudu-transcript/SKILL.md`.

A signal (SIGINT or SIGTERM) is a cancellation request. A second signal exits immediately and skips runtime cleanup.

### Transcription job

One execution of the complete workflow for exactly one source and one Whisper model. A job is represented by `JobRequest` and produces either one transcript path or an error.

Do not call this a batch: the current application processes one source per job.

### Source

The media selected for a transcription job. There are two supported source kinds:

- **Local source** — an existing audio or video file selected from the computer.
- **URL source** — one public HTTP or HTTPS media URL resolved and downloaded through yt-dlp.

A URL source is not a playlist, live stream, or authenticated/private download workflow.

### Prepared input

The local media file that is ready to upload to Colab, together with its chosen transcript destination and any temporary-directory ownership.

For a local source, the prepared input refers directly to the selected file. For a URL source, it refers to the temporary file produced by yt-dlp.

### Temporary download

The media downloaded for a URL source into a unique directory under the operating system's temporary directory. Pudu Transcript owns this directory and removes it after the job, including failure paths where possible.

### Disposable runtime

A named Google Colab runtime requested with a T4 GPU for one transcription job. Media is uploaded directly to `/content`; Google Drive is not mounted or used.

The Colab sidecar retries a timed-out allocation POST or a POST that returns HTTP 502, 503, or 504 once. It checks the same notebook for a late assignment before retrying. Allocation has an 11-minute process deadline and finishes before cancellation is honored.

Pudu Transcript makes one named stop attempt after allocation starts, including after a failure or cancellation. If allocation times out or ends with a gateway failure and the named session is missing, the job warns that release could not be confirmed and tells the user how to inspect active sessions. A cleanup failure is also reported as a warning because the runtime may still require manual release.

### Whisper model

The supported transcription quality choice. The current closed set is:

- `large-v3-turbo` — shown as **Faster**; estimated at approximately 0.05 seconds of processing per second of media.
- `large-v3` — shown as **More Accurate**; estimated at approximately 0.33 seconds of processing per second of media.

The estimate is advisory. It is calculated after upload when ffprobe can determine media duration.

### Transcription language

The language Whisper is told the media is spoken in: one of Whisper's 100 language codes, or `auto`. It defaults to Spanish (`es`), and the desktop app and the command-line interface always let the user choose it.

Whisper transcribes; it does not translate. A fixed language that differs from the speech yields a garbled transcript that drifts between languages. `auto` makes Whisper detect the language from the first 30 seconds and apply it to the whole file, so a recording that mixes languages needs its dominant language or one job per language. Each job logs the language Whisper used.

### Transcript

A UTF-8 `.txt` file containing the trimmed transcription followed by a newline.

Transcript placement follows the source:

- Local source: beside the selected media file, using the same stem and a `.txt` extension.
- URL source: in the user's `Downloads` directory when `HOME` is available; otherwise in the current directory.

Pudu Transcript never overwrites an existing transcript. It appends `-2`, `-3`, and so on until an available filename is found.

### Stage

The user-visible lifecycle position of a transcription job:

1. `Queued`
2. `DownloadingSource` — URL sources only
3. `Allocating`
4. `Uploading`
5. `Installing`
6. `Transcribing`
7. `Downloading`
8. `CleaningUp`
9. `Complete`, `Failed`, or `Cancelled`

Stages drive progress presentation. They are not persisted and do not provide resumability.

A cancelled transcription job is one stopped at the user's request, including a request to close the application. It reaches `Cancelled` after cleanup has been attempted; a transcript already saved successfully remains `Complete`.

### Job event

A message emitted by the job runner and reduced into the in-memory UI status. Events communicate stage changes, log lines, time estimates, and the terminal result.

### Sidecar

An external executable used by Pudu Transcript:

- `colab` — allocates and controls the remote runtime.
- `yt-dlp` — downloads URL sources.
- `deno` — optional JavaScript runtime supplied to yt-dlp for extraction support.

Pudu Transcript resolves each tool in this order:

1. Its `PUDU_TRANSCRIPT_*_PATH` environment override.
2. An adjacent `libexec` directory in a packaged distribution.
3. `sidecars/<architecture>-<operating-system>/` during development.
4. The user's `PATH`.


### Portable Linux distribution

The output of `scripts/package-sidecars.sh`. It contains the Pudu Transcript binary, pinned standalone sidecars, and their required license files under `dist/pudu-transcript-x86_64-linux`.

The upstream Colab CLI, yt-dlp, and Deno revisions are pinned in `sidecars.lock` for reproducible packaging.

### Release archive

A self-contained x86_64 Linux archive produced by `scripts/release-linux.sh`. It contains the Pudu Transcript binary, the `colab`, `yt-dlp`, and Deno sidecars under `libexec`, and the required license files.

The macOS distribution is an `.app` packaged in a compressed `.dmg` and `.zip`, with sidecars under the app bundle's resources. The Windows distribution is a native executable and native `yt-dlp`/Deno sidecars; its Linux `colab` sidecar is installed into an Ubuntu WSL distribution by `install-windows.ps1`.

### Distribution manifest

The shell-readable contract in `packaging/distribution-manifest.sh` that defines release package, archive, binary, manifest, and checksum names. Local packaging, GitHub release publishing, and the Linux installer consume this one contract so artifact names cannot drift between them.

## Job workflow

1. Validate and prepare the selected source.
2. For a URL source, download one eligible media item with yt-dlp.
3. Allocate a named Colab runtime with a T4 GPU.
4. Upload the prepared input to `/content/pudu-transcript_input.<extension>`.
5. Probe media duration when possible and emit an estimate.
6. Install `openai-whisper` in the disposable runtime.
7. Execute a generated Python script that requires CUDA and transcribes in the transcription language with FP16 enabled, then reports the language Whisper used.
8. Write the remote transcript to `/content/pudu-transcript_transcript.txt`.
9. Download the transcript to its collision-safe local destination.
10. Stop the Colab runtime.
11. Remove temporary URL media.
12. Report `Complete` with the transcript path or `Failed` with a human-readable error.

## URL-source rules

URL ingestion deliberately applies these restrictions:

- Only complete `http://` or `https://` URLs are accepted.
- User yt-dlp configuration is ignored.
- Playlists are disabled.
- Live streams are rejected.
- Known-duration media is capped at six hours.
- The downloaded file is capped at 2 GiB.
- The best available audio format is preferred.
- The URL is passed directly to the process without a shell.
- Users are responsible for having authorization to download the media.

## Product and privacy constraints

- Media is uploaded to a temporary Google Colab session for processing.
- The UI warns users not to submit sensitive, confidential, or personal media.
- Colab authentication is a one-time external CLI operation performed with `colab whoami`.
- A running job disables source, language, and model changes.
- Only the latest eight activity log entries are shown in the compact log view.
- Missing required tools prevent a job from starting and surface setup guidance.

## Prototype boundaries

The following are intentionally outside the current domain:

- Persistent job history or settings
- Resume or retry after application exit
- Multiple concurrent jobs
- Batch transcription
- Multiple output formats or subtitle generation
- Translating a transcript into another language
- Editing or post-processing transcript content
- Google Drive integration
- Notebook-driven execution
- CPU transcription fallback
- Production guarantees, telemetry, accounts, or cloud-hosted coordination

## Code map

- `src/main.rs` — entry point; dispatches to the command-line interface or the desktop app. Also desktop presentation, source/model selection, in-memory job status, and event reduction.
- `src/cli.rs` — command-line interface: argument parsing, help text, progress and JSON event output, signal cancellation, and exit codes.
- `skills/pudu-transcript/SKILL.md` — agent skill printed by `pudu-transcript --skill`.
- `src/job/mod.rs` — the transcription-job interface and complete lifecycle orchestration.
- `src/job/runtime.rs` — internal Colab runtime adapter, command execution, and generated remote scripts.
- `src/job/source.rs` — internal local and URL source adapter, output naming, and temporary-download ownership.
- `src/job/language.rs` — the transcription language and Whisper's language codes.
- `src/job/tools.rs` — internal cross-platform sidecar discovery and availability checks.
- `assets/main.css` — the single centered workflow's visual design and responsive behavior.
- `transcripciones_mi.py` — historical Drive-based notebook workflow.
- `scripts/package-sidecars.sh` — portable x86_64 Linux distribution with pinned sidecars.
- `scripts/release-linux.sh` — self-contained x86_64 Linux release archive with pinned sidecars.
- `scripts/package-macos.sh` — macOS `.app`, compressed DMG, and ZIP with pinned sidecars.
- `scripts/package-windows.ps1` — Windows ZIP with native sidecars and the Linux Colab sidecar for WSL.
- `scripts/install-windows.ps1` — installs the Windows package and copies Colab into Ubuntu WSL.
- `scripts/publish-release.sh` — validated GitHub release publication from the canonical artifact set.
- `packaging/distribution-manifest.sh` — canonical release artifact names shared by packaging, publishing, and installation.
- `packaging/colab_entry.py` — PyInstaller entry point for the bundled Colab CLI.
- `sidecars.lock` — pinned upstream sidecar revisions and Deno checksum.

## Naming guidance

Use the terms in this document consistently:

- Use **transcription job**, not task, batch, or session, for the complete user-requested operation.
- Use **disposable runtime** for the remote Colab runtime.
- Use **source** for the selected local file or public URL.
- Use **prepared input** for the local media ready for upload.
- Use **temporary download** for URL media stored locally during a job.
- Use **transcript** for the resulting `.txt` file.
- Use **sidecar** for the external `colab`, `yt-dlp`, or `deno` executable.
- Use **portable Linux distribution** for the sidecar-bundled package.
- Use **release archive** for the self-contained x86_64 Linux archive.
- Use **distribution manifest** for the shared release artifact naming contract.
