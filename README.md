# Pudu Transcript

Pudu Transcript turns a local audio or video file, or a public media URL, into
a Spanish text transcript. It uses a temporary Google Colab GPU and saves the
transcript on your computer.

## Install

Download the latest release for your system from [Releases](https://github.com/fgonzalezurriola/pudu-transcript/releases).

### Linux

The Linux release supports x86_64.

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

1. Open PowerShell as Administrator and install WSL if needed:

   ```powershell
   wsl --install -d Ubuntu
   ```

2. Restart Windows if requested and finish setting up Ubuntu.
3. Download and extract `pudu-transcript-x86_64-windows.zip` from [Releases](https://github.com/fgonzalezurriola/pudu-transcript/releases).
4. Run the installer from the extracted directory:

   ```powershell
   .\install-windows.ps1
   ```

Start the app with:

```powershell
& "$env:LOCALAPPDATA\PuduTranscript\pudu-transcript.exe"
```

Authenticate Colab once before the first transcription:

```powershell
wsl -d Ubuntu --exec /usr/local/lib/pudu-transcript/colab whoami
```

If you installed another WSL distribution, replace `Ubuntu` with its name and
set `PUDU_TRANSCRIPT_WSL_DISTRO` to the same name before starting the app.

## Before you start

The app uploads media to a temporary Google Colab session. Do not use it for
private or sensitive files. Only download media you are allowed to access.
