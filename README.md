# Pudu Transcript

Pudu Transcript is a desktop app for turning local media files and public video
or audio URLs into text. It uses OpenAI Whisper on temporary Google Colab GPU
sessions, then saves the transcript locally.

This is an early prototype. See [DEV.md](DEV.md) for local development,
packaging, and release builds.

## Install on Linux

The repository is private, so authenticate with GitHub first:

```bash
export GH_TOKEN="$(gh auth token)"
curl -fsSL -H "Authorization: Bearer $GH_TOKEN" https://raw.githubusercontent.com/fgonzalezurriola/pudu-transcript/master/install.sh | sh
```
