# Recordings in other languages come out as garbled Spanish

Status: resolved

## Problem

Every transcription job forces Whisper to Spanish (`language="es"` in the generated remote script). Whisper does not translate. When the speech is in another language, forcing Spanish produces a garbled, partly invented "Spanish" transcript, and the decoder can drift back to the real language partway through.

Observed on 2026-11-24 with a 57.6-minute English lecture: three phone recordings joined into one file and transcribed in one `pudu-transcript transcribe` run from the CLI. The job completed and released its runtime, but:

- The first ~30% of the transcript is pseudo-Spanish with repeated phrases and stray Cyrillic, Korean, and Chinese fragments. It is only good for recovering names and topics.
- The middle ~60% is English despite the forced language, and reads well.
- The last ~10% falls back into broken Spanish with repetition loops.

Neither the desktop app nor the CLI lets the user choose the language, and `CONTEXT.md` lists transcription-language selection as out of scope.

## Requirements

- The transcription language can always be selected, in the desktop app and in the CLI.
- The choices are every language code Whisper accepts, plus automatic detection.
- Spanish stays the default, so a job where nothing is chosen behaves as before.
- An unsupported language is rejected before a Colab runtime is allocated.
- The job reports the language Whisper used, so automatic detection can be checked.
- The agent skill tells agents to pass the language spoken in the recording.

## Notes

- Whisper's automatic detection listens to the first 30 seconds only and applies that language to the whole file. A recording that mixes languages needs either its dominant language or one job per language.
- The repetition loops most likely follow from the forced wrong language. If they persist with the correct language, track `condition_on_previous_text` in a separate issue.

## Comments

### 2026-11-24: resolved

The transcription language is now part of every transcription job (`JobRequest.language`, `src/job/language.rs`). It accepts Whisper's 100 language codes or `auto`, and defaults to Spanish.

- Desktop app: an "Idioma del audio / Spoken Language" selector between the source and the quality picker, with "Detect automatically" and every language sorted by its localized name. Names live in both `.ftl` catalogs; a test checks that every code has a name in each.
- CLI: `transcribe --language <code|auto>` (`-l`), validated before any sidecar runs (exit 2), and a `languages [--json]` command.
- The remote script passes `language="<code>"` or `language=None` to Whisper and prints the language it used. The job logs `Transcript language: <code>` or `Detected language: <code>`.
- The agent skill now treats the spoken language as part of confirming the source, and passes `--language` in its example command.
- `CONTEXT.md` no longer lists language selection as out of scope; translation is out of scope instead.

Verified: 27 unit tests and pedantic clippy pass. A fake `colab` confirmed the CLI end to end for `en` and `auto`. The generated script ran against stub `torch` and `whisper` modules and received `language="en"` and `language=None`. The desktop selector was checked visually in Spanish. A real Colab run with a non-Spanish recording is still pending.
