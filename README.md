# Pudu Transcript

Pudu Transcript is a desktop app for turning local media files and public video
or audio URLs into text. It uses OpenAI Whisper on temporary Google Colab GPU
sessions, then saves the transcript locally.

This is an early prototype. See [DEV.md](DEV.md) for local development,
packaging, and release builds.

## Install

Choose one of these three installation paths from [Releases](https://github.com/fgonzalezurriola/pudu-transcript/releases).

### Linux

The supported release is x86_64 Linux. The installer downloads the application
and its pinned sidecars (`colab`, `yt-dlp`, and Deno):

```bash
curl -fsSL https://raw.githubusercontent.com/fgonzalezurriola/pudu-transcript/master/install.sh | sh
```

The default command is `pudu-transcript`. The installer places it under
`~/.local/bin`; set `PUDU_INSTALL_DIR` to choose another directory.

Authenticate Colab once before the first transcription:

```bash
colab whoami
```

### macOS

Download the `.dmg` for the Mac architecture from Releases:

- Apple Silicon: `pudu-transcript-arm64-macos.dmg`
- Intel: `pudu-transcript-x86_64-macos.dmg`

Open the compressed DMG and drag **Pudu Transcript.app** to Applications. The
DMG contains the application plus the `colab`, `yt-dlp`, and Deno sidecars.

The release builder is:

```bash
bash scripts/package-macos.sh
```

It produces both a compressed `.dmg` and a `.zip` in `dist/releases/`. Set
`MACOS_SIGNING_IDENTITY` to sign the app and `APPLE_NOTARY_PROFILE` to submit
and staple the notarization ticket.

### Windows + WSL

Windows requires WSL 2 and an Ubuntu distribution because the Google Colab CLI
does not provide a native Windows executable.

1. Open PowerShell as Administrator and install WSL if needed:

   ```powershell
   wsl --install -d Ubuntu
   ```

2. Restart Windows if requested and complete Ubuntu's first launch setup.
3. Download and extract `pudu-transcript-x86_64-windows.zip`.
4. Run the installer from the extracted directory:

   ```powershell
   .\install-windows.ps1
   ```

The installer copies the native Windows sidecars and installs the Linux
`colab` sidecar into Ubuntu. Start the app with:

```powershell
& "$env:LOCALAPPDATA\PuduTranscript\pudu-transcript.exe"
```

WSL is started on demand. The transcription itself still runs on the remote
Colab GPU; WSL only launches the local Colab CLI. The default WSL distribution
is `Ubuntu`. To use another distribution, pass `-Distro` to the installer and
set `PUDU_TRANSCRIPT_WSL_DISTRO` to the same name before starting the app.

The Windows release builder is:

```powershell
.\scripts\package-windows.ps1
```

It requires a previously built Linux `colab` sidecar, available at
`sidecars\x86_64-linux\colab` or passed through `-ColabSidecarPath`.
