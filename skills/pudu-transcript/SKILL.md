---
name: pudu-transcript
description: Transcribe speech in Spanish, English, or any other Whisper language from a local audio/video file or a public media URL (YouTube or any yt-dlp site) into a plain-text .txt transcript, using the pudu-transcript CLI and a disposable Google Colab GPU.
---

# Pudu Transcript

`pudu-transcript` turns audio or video sources into plain-text transcripts, one `.txt` per source, with no timestamps or speaker labels. Each source is a **transcription job**: Pudu rents a Google Colab T4 GPU, uploads the media, runs Whisper, downloads the `.txt`, and releases the GPU. Several sources given to one `transcribe` call form a **queue** that shares one GPU session, so Whisper is installed and loaded once.

`pudu-transcript <command> --help` documents every flag and exit code. This skill covers the workflow and the parts help cannot show.

## Workflow

1. **Check setup.** Run `pudu-transcript doctor`. Done when it exits 0.
   - Exit 3 with a missing sidecar: show the user the doctor output and stop.
   - Exit 3 with Colab authentication required: sign-in needs a person at a terminal, because it prints a URL and waits for a pasted code. Give the user the exact command doctor prints, ask them to run it, and run `doctor` again once they confirm.
2. **Confirm the source and its language.** The media is uploaded to a Google Colab VM, so submit only what the user asked to transcribe, and for a URL only media they are allowed to download. A source is an existing local file or a public `http(s)` URL: no live streams, at most 6 hours and 2 GiB each. A playlist link needs `--playlist`, which transcribes each of its videos, up to 200; without it the command exits 2 and reports the playlist's size, so you can confirm with the user first.

   Done when you know the language spoken in the recording, from the user or from clear context. Whisper transcribes in the language it is given and does not translate, and the default is Spanish: an English lecture run without `--language en` comes out as garbled pseudo-Spanish. `pudu-transcript languages` lists the codes. When the language is unknown, use `--language auto`; detection listens to the first 30 seconds and applies that language to the whole file. For a recording that mixes languages, ask the user which language to use, or split the file and run one job per part.
3. **Start the job in the background.** A job takes minutes even for a short clip: allocating the GPU, installing Whisper, and loading the model come before transcription starts. Run it detached, with JSON events going to a log file, so no tool-call timeout cuts it short:

   ```bash
   pudu-transcript transcribe --json --language <code> "<file-or-url>" > pudu-job.jsonl 2> pudu-job.err &
   ```

   To transcribe several sources in the same language, pass them all to one call instead of starting several jobs: they share one GPU session and finish sooner. Use `--model accurate` only when the user asks for higher accuracy; its transcription stage takes about 6 times longer than the default's. Run one `transcribe` at a time: Colab GPU quota is per account.
4. **Follow progress.** Each log line is one JSON event. `stage` events carry `stage` and `progress` (0 to 100). After the upload, an `estimate` event gives `processing_seconds` for the transcription stage; space your checks by that estimate.
5. **Read the result.** The job is over when the process has exited and the last log line is a `finished` event. With several sources, the first line is a `queue` event listing them, each source's events carry its zero-based `item` index and end with that item's own `finished` event, and the last line is `queue_finished` with the counts; the exit code is 0 only when every source completed. Read each item's `finished` event as below:
   - `"status":"complete"`: `transcript` is the absolute path of the `.txt`. Read the transcript from that path. A `log` event just before it says which language Whisper used (`Transcript language: en` or `Detected language: en`); when that is not the spoken language, rerun the job with the right `--language`.
   - `"status":"failed"`: report `error` to the user.
   - `"status":"cancelled"`: the job was stopped by a signal.

   If the job fails during `allocating`, report the terminal error and any `cleanup_warning` to the user, then stop. Do not start another job. If the named stop returned that the session was missing, relay the session inspection instructions and omit the stop command.

   Report any `cleanup_warning` even if the transcript was saved. Include any manual cleanup instructions the warning gives.

## Where transcripts land

- Local source: beside the media file, same name with `.txt`.
- URL source: in `~/Downloads`, named after the video title and id.
- An existing file is never overwritten: the job adds `-2`, `-3`, and so on. Take the path from the `finished` event.

## Stopping a job

Send one SIGINT or SIGTERM (`kill <pid>`) and wait for the process to exit. If allocation is underway, wait for it to return within its 11-minute budget. Runtime cleanup then has up to 90 seconds. A second signal exits at once and can leave the runtime running.
