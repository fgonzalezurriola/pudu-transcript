# Pudu Transcript

Pudu Transcript turns audio and video files, public media links, and whole
playlists into text transcripts. Choose the language spoken in the recording
(Spanish by default, or any of Whisper's 100 languages), or let it detect the
language. It uses a temporary Google Colab GPU and saves each transcript on
your computer.

![The queue transcribing two files and a playlist](docs/screenshots/queue.png)

## Install

Download the latest release for your system from [Releases](https://github.com/fgonzalezurriola/pudu-transcript/releases).

### Linux

The Linux release supports x86_64 on Wayland or X11. The app draws its window
with Vulkan, so it needs a graphics driver with Vulkan support, such as Mesa's
`vulkan-radeon`, `vulkan-intel`, or `nvidia-utils`.

Run the installer:

```bash
curl -fsSL https://raw.githubusercontent.com/fgonzalezurriola/pudu-transcript/master/install.sh | sh
```

It installs the app in `~/.local/bin`. Set `PUDU_INSTALL_DIR` first if you
want to use another directory.

Authenticate Colab once before the first transcription:

```bash
~/.local/bin/libexec/colab whoami
```

Open the URL it prints and paste the authorization code back into the
terminal. If you set `PUDU_INSTALL_DIR`, use that directory in the command.

### macOS

Download the DMG for your Mac:

- Apple Silicon: `pudu-transcript-arm64-macos.dmg`
- Intel: `pudu-transcript-x86_64-macos.dmg`

Open the DMG and drag **Pudu Transcript.app** to Applications.

Authenticate Colab once before the first transcription:

```bash
"/Applications/Pudu Transcript.app/Contents/MacOS/libexec/colab" whoami
```

### Windows

Windows requires WSL 2 and an Ubuntu distribution. The app runs on Windows,
while the Colab command runs inside WSL.

1. Download and extract `pudu-transcript-x86_64-windows.zip` from [Releases](https://github.com/fgonzalezurriola/pudu-transcript/releases).
2. Run `pudu-transcript.exe` from the extracted folder.
3. Click **Set up Windows**. The setup window installs WSL and Ubuntu if needed,
   installs the app and Colab, and walks you through Colab authentication.
4. Accept the Windows administrator prompt for WSL installation. If a restart
   is requested, restart Windows and click **Set up Windows** again. If prompted,
   open Ubuntu from Start and finish creating your Linux user before continuing.

The app rechecks its components after setup, so you can start a transcription
without restarting it. You can also run `install-windows.ps1` manually.

The installer creates a Start menu shortcut and remembers the selected WSL
distribution. For another distribution, pass `-Distro <name>` to the installer.

Start the app with:

```powershell
& "$env:LOCALAPPDATA\PuduTranscript\pudu-transcript.exe"
```

Authenticate Colab once before the first transcription:

```powershell
wsl -d Ubuntu --exec /usr/local/lib/pudu-transcript/colab whoami
```

If you installed another WSL distribution, replace `Ubuntu` with its name and
the installer saves `PUDU_TRANSCRIPT_WSL_DISTRO` for subsequent launches.
Restart your terminal if it was open during installation.

## Before you start

The app uploads media to a temporary Google Colab session. Do not use it for
private or sensitive files. Only download media you are allowed to access.

## Transcribe several files or links

Add media under **Files** (choose files, drop files or folders on the window,
or paste them with Ctrl+V) or paste links under **Links**, one per line. A
playlist link adds each of its videos, up to 200. A video link that belongs to
a playlist adds that video, with **Add whole playlist** beside it. Private or
deleted videos are marked before the run starts.

Everything in the queue shares one Colab session: the GPU starts and Whisper
installs once, and the next item downloads while the current one transcribes.
You can skip or remove an item, retry the ones that failed, and cancel the
whole queue. A failed item does not stop the rest.

Each transcript is saved as a `.txt` file beside its media file, or in your
Downloads folder for links. Existing files are never overwritten; a new name
gets a numeric suffix. Select **Open** to open a transcript in your default
text editor, or **Show in folder** to find it.

Closing the window during a run cancels it. The window stays open until the
Colab session is released, then closes. If Colab cannot be released, it stays
open and shows the command for releasing the runtime manually.

## Command line

Give `pudu-transcript` a command to use it without a window. Without a command,
it opens the desktop app.

```bash
pudu-transcript --help                 # commands, examples, and exit codes
pudu-transcript help transcribe        # every option of one command
pudu-transcript doctor                 # check the sidecars and Colab sign-in
pudu-transcript transcribe entrevista.mp3            # Spanish; prints the transcript path
pudu-transcript transcribe --language en lecture.m4a
pudu-transcript transcribe --json --language auto 'https://www.youtube.com/watch?v=…'
pudu-transcript transcribe a.mp3 b.m4a 'https://…'   # one Colab session for all three
pudu-transcript transcribe --playlist 'https://www.youtube.com/playlist?list=…'
pudu-transcript languages              # every value --language accepts
pudu-transcript models                 # the transcription quality options
```

Whisper does not translate: pick the language actually spoken, or `auto`.
Progress goes to stderr and the transcript path to stdout. `--json` prints one
JSON event per line instead. Ctrl-C cancels the job and releases the Colab
runtime.

Several sources share one runtime. A playlist link needs `--playlist`;
without it the command exits with code 2 and reports how many videos the
playlist has. The exit code is 0 only when every source was transcribed.

On Windows the executable has no console window, so read its output through a
pipe or redirect, for example `pudu-transcript.exe --help | Out-String`.

## AI agents

`pudu-transcript --skill` prints a [SKILL.md](skills/pudu-transcript/SKILL.md)
that teaches an AI agent the whole workflow: checking setup, choosing the
spoken language, running a job in the background, reading its JSON events, and
handling failures. Tell your agent to run it, or install it as a skill. For
Claude Code:

```bash
mkdir -p ~/.claude/skills/pudu-transcript
pudu-transcript --skill > ~/.claude/skills/pudu-transcript/SKILL.md
```

For another agent, write the file to the skills directory it reads. Run the
command again after updating Pudu Transcript so the installed skill matches the
new version.

## Troubleshooting: inspect active Colab sessions

If allocation times out or reports that Colab's allocation service is
temporarily unavailable, check for an active runtime before starting another
job. Run the command for your installation.

| Platform | Command |
| --- | --- |
| Linux | `~/.local/bin/libexec/colab sessions` |
| macOS | `"/Applications/Pudu Transcript.app/Contents/MacOS/libexec/colab" sessions` |
| Windows (PowerShell) | `wsl.exe --distribution Ubuntu --exec /usr/local/lib/pudu-transcript/colab sessions` |

On Linux, use your install directory if you set `PUDU_INSTALL_DIR`. On
Windows, use the distribution you selected during setup. If the app prints
a cleanup warning with a command, it already includes the resolved sidecar
path and WSL distribution. Use Colab's session manager to check for an
unnamed runtime.
