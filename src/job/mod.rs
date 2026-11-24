mod language;
mod process;
mod runtime;
mod source;
mod tools;

use std::path::PathBuf;

pub use language::TranscriptionLanguage;
pub use process::Cancellation;
pub use source::JobSource;

use runtime::ColabTranscriber;
use source::{PreparedInput, SystemSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Queued,
    DownloadingSource,
    Allocating,
    Uploading,
    Installing,
    Transcribing,
    Downloading,
    CleaningUp,
    Complete,
    Failed,
    Cancelled,
}

impl Stage {
    pub const fn progress(self) -> u8 {
        match self {
            Self::Queued => 2,
            Self::DownloadingSource => 10,
            Self::Allocating => 20,
            Self::Uploading => 32,
            Self::Installing => 48,
            Self::Transcribing => 70,
            Self::Downloading => 88,
            Self::CleaningUp => 96,
            Self::Complete | Self::Failed | Self::Cancelled => 100,
        }
    }
}

#[derive(Clone, Debug)]
pub enum JobEvent {
    Stage(Stage),
    Log(String),
    CleanupWarning(String),
    Cancelled,
    Estimate(TimeEstimate),
    Finished(Result<PathBuf, String>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeEstimate {
    pub media_seconds: f64,
    pub processing_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhisperModel {
    LargeV3Turbo,
    LargeV3,
}

impl WhisperModel {
    pub const fn identifier(self) -> &'static str {
        match self {
            Self::LargeV3Turbo => "large-v3-turbo",
            Self::LargeV3 => "large-v3",
        }
    }

    /// Advisory seconds of processing per second of media.
    pub const fn processing_factor(self) -> f64 {
        match self {
            Self::LargeV3Turbo => 0.05,
            Self::LargeV3 => 0.33,
        }
    }

    fn estimate(self, media_seconds: f64) -> TimeEstimate {
        TimeEstimate {
            media_seconds,
            processing_seconds: media_seconds * self.processing_factor(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct JobRequest {
    pub source: JobSource,
    pub model: WhisperModel,
    pub language: TranscriptionLanguage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub colab: bool,
    pub yt_dlp: bool,
    pub deno: bool,
}

pub fn capabilities() -> Capabilities {
    Capabilities {
        colab: runtime::is_available(),
        yt_dlp: source::yt_dlp_is_available(),
        deno: source::deno_is_available(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sidecar {
    Colab,
    YtDlp,
    Deno,
}

impl Sidecar {
    pub const ALL: [Self; 3] = [Self::Colab, Self::YtDlp, Self::Deno];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Colab => "colab",
            Self::YtDlp => "yt-dlp",
            Self::Deno => "deno",
        }
    }

    pub fn is_available(self) -> bool {
        match self {
            Self::Colab => runtime::is_available(),
            Self::YtDlp => source::yt_dlp_is_available(),
            Self::Deno => source::deno_is_available(),
        }
    }

    /// The resolved executable. Windows runs `colab` inside WSL, so it has no
    /// local path there.
    pub fn location(self) -> Option<PathBuf> {
        let environment_override = match self {
            Self::Colab if cfg!(windows) => return None,
            Self::Colab => runtime::COLAB_ENV,
            Self::YtDlp => source::YT_DLP_ENV,
            Self::Deno => source::DENO_ENV,
        };
        tools::resolve(self.name(), environment_override)
    }
}

/// Verify cached Colab credentials without starting an interactive sign-in.
pub fn check_colab_authentication() -> Result<(), String> {
    runtime::check_authentication()
}

/// The command a person runs once in a terminal to authenticate Colab.
pub fn colab_authentication_command() -> Option<String> {
    runtime::authentication_command()
}

trait SourceAdapter {
    fn prepare(
        &self,
        source: &JobSource,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PreparedInput, String>;
}

trait TranscriberAdapter {
    fn transcribe(
        &self,
        input: &PreparedInput,
        model: WhisperModel,
        language: TranscriptionLanguage,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PathBuf, String>;
}

pub fn run(request: &JobRequest, cancellation: &Cancellation, mut emit: impl FnMut(JobEvent)) {
    run_with(
        request,
        &SystemSource,
        &ColabTranscriber,
        cancellation,
        &mut emit,
    );
}

fn run_with(
    request: &JobRequest,
    source: &dyn SourceAdapter,
    transcriber: &dyn TranscriberAdapter,
    cancellation: &Cancellation,
    emit: &mut dyn FnMut(JobEvent),
) {
    let mut prepared = match source.prepare(&request.source, cancellation, emit) {
        Ok(prepared) => prepared,
        Err(error) => {
            fail(error, cancellation, emit);
            return;
        }
    };

    let result = transcriber.transcribe(
        &prepared,
        request.model,
        request.language,
        cancellation,
        emit,
    );
    if let Err(warning) = prepared.cleanup() {
        emit(JobEvent::CleanupWarning(warning));
    }
    match result {
        Ok(output) => {
            emit(JobEvent::Stage(Stage::Complete));
            emit(JobEvent::Finished(Ok(output)));
        }
        Err(error) => fail(error, cancellation, emit),
    }
}

fn fail(error: String, cancellation: &Cancellation, emit: &mut dyn FnMut(JobEvent)) {
    if cancellation.is_requested() {
        emit(JobEvent::Cancelled);
        return;
    }
    emit(JobEvent::Stage(Stage::Failed));
    emit(JobEvent::Finished(Err(error)));
}

pub fn format_time(seconds: f64) -> String {
    runtime::format_time(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn run_fake_pipeline_case(mode: &str) {
        use std::{
            fs, thread,
            time::{Duration, Instant},
        };
        let root = PathBuf::from(std::env::var_os("PUDU_FAKE_ROOT").unwrap());
        let cancellation = Cancellation::default();
        let trigger = cancellation.clone();
        let marker = root.join(if mode == "cancel-alloc" {
            "allocating"
        } else {
            "transcribing"
        });
        let cancel_thread = mode.starts_with("cancel").then(|| {
            thread::spawn(move || {
                let started = Instant::now();
                while !marker.exists() && started.elapsed() < Duration::from_secs(5) {
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(marker.exists(), "Fake Colab did not reach transcription");
                trigger.cancel();
            })
        });
        if mode == "before" {
            cancellation.cancel();
        }
        let mut events = Vec::new();
        run(
            &JobRequest {
                source: if mode == "cancel-url" {
                    JobSource::Url("https://example.test/media".to_owned())
                } else {
                    JobSource::Local(root.join("input.media"))
                },
                model: WhisperModel::LargeV3,
                language: TranscriptionLanguage::SPANISH,
            },
            &cancellation,
            |event| events.push(event),
        );
        if let Some(thread) = cancel_thread {
            thread.join().unwrap();
        }
        if mode == "before" {
            assert!(!root.join("commands").exists());
            assert!(matches!(events.last(), Some(JobEvent::Cancelled)));
        } else {
            let commands = fs::read_to_string(root.join("commands")).unwrap();
            assert!(
                commands.lines().filter(|&line| line == "stop").count() == 1,
                "Expected one named stop: {commands}"
            );
            assert_eq!(
                fs::read_to_string(root.join("new-env")).unwrap(),
                "150 1 10"
            );
            assert_eq!(fs::read_to_string(root.join("stop-env")).unwrap(), "  ");
            assert_eq!(
                fs::read_to_string(root.join("stop-session")).unwrap(),
                fs::read_to_string(root.join("new-session")).unwrap()
            );
            let cleanup = events
                .iter()
                .position(|event| matches!(event, JobEvent::Stage(Stage::CleaningUp)))
                .unwrap();
            assert!(cleanup < events.len() - 1);
            if mode.starts_with("cancel") {
                assert!(matches!(events.last(), Some(JobEvent::Cancelled)));
                assert!(!root.join("input.txt").exists());
                if mode == "cancel-alloc" {
                    assert!(!commands.lines().any(|line| line == "upload"));
                    assert!(root.join("allocated").exists());
                    assert_runtime_released(&events);
                }
                if mode == "cancel-url" {
                    let downloaded =
                        PathBuf::from(fs::read_to_string(root.join("downloaded-path")).unwrap());
                    assert!(
                        !downloaded.parent().unwrap().exists(),
                        "Temporary download survived cancellation"
                    );
                }
            } else if mode.starts_with("alloc-") {
                assert_allocation_failure(mode, &root, &events, &commands);
            } else {
                assert_completed_pipeline(&root, &events, mode == "stop-fails");
                if mode == "success" {
                    assert_runtime_released(&events);
                }
            }
            assert!(!fs::read_dir(&root).unwrap().any(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".pudu-transcript-")
            }));
        }
    }

    #[cfg(unix)]
    fn assert_runtime_released(events: &[JobEvent]) {
        assert!(
            events
                .iter()
                .any(|event| matches!(event, JobEvent::Log(line) if line == "Runtime released"))
        );
    }

    #[cfg(unix)]
    fn assert_allocation_failure(
        mode: &str,
        root: &std::path::Path,
        events: &[JobEvent],
        commands: &str,
    ) {
        let expected = match mode {
            "alloc-deadline" | "alloc-timeout" => {
                "Timed out waiting for Colab to confirm a T4 runtime. Check active Colab sessions before trying again."
            }
            "alloc-gateway" => {
                "Colab's allocation service is temporarily unavailable. Check active Colab sessions before trying again."
            }
            "alloc-refusal" => "[colab] Backend rejected accelerator 'T4'.",
            "alloc-limit" => "[colab] Allocation refused (precondition failed).",
            "alloc-auth" => "[colab] Authentication required.",
            _ => panic!("Unexpected fake mode {mode}"),
        };
        assert_eq!(commands, "new\nstop\n");
        assert!(matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == expected));
        assert!(!events.iter().any(
            |event| matches!(event, JobEvent::Log(line) if line.starts_with("Runtime released"))
        ));
        let warning = events.iter().find_map(|event| match event {
            JobEvent::CleanupWarning(message) => Some(message),
            _ => None,
        });
        let language = crate::i18n::Language::English;
        let mut desktop = crate::desktop::JobStatus::ready(language);
        for event in events.iter().cloned() {
            desktop.apply(event, language);
        }
        assert_eq!(desktop.error.as_deref(), Some(expected));
        assert_eq!(desktop.cleanup_warning.as_ref(), warning);
        if matches!(mode, "alloc-deadline" | "alloc-timeout" | "alloc-gateway") {
            let colab = root.join("colab");
            let colab = colab.display();
            assert_eq!(
                warning.unwrap(),
                &format!(
                    "Colab never confirmed the runtime, so its release could not be confirmed. Run `{colab} sessions` to inspect active sessions. Use Colab's session manager to check for an unnamed runtime."
                )
            );
        } else {
            assert!(warning.is_none());
        }
    }

    #[cfg(unix)]
    fn assert_completed_pipeline(
        root: &std::path::Path,
        events: &[JobEvent],
        cleanup_failed: bool,
    ) {
        use std::fs;
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Ok(path))) if path == &root.join("input-2.txt"))
        );
        assert_eq!(
            fs::read_to_string(root.join("input.txt")).unwrap(),
            "other file"
        );
        assert_eq!(
            fs::read_to_string(root.join("input-2.txt")).unwrap(),
            "transcript\n"
        );
        assert!(
            fs::read_to_string(root.join("timeout"))
                .unwrap()
                .trim()
                .parse::<u64>()
                .unwrap()
                > 7128
        );
        assert_eq!(
            events
                .iter()
                .any(|event| matches!(event, JobEvent::CleanupWarning(_))),
            cleanup_failed
        );
    }

    #[cfg(unix)]
    #[test]
    fn pipeline_cancels_cleans_up_and_publishes_without_overwriting() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        if let Ok(mode) = std::env::var("PUDU_TEST_PIPELINE_MODE") {
            run_fake_pipeline_case(&mode);
            return;
        }

        for mode in [
            "before",
            "cancel",
            "cancel-alloc",
            "cancel-url",
            "success",
            "stop-fails",
            "alloc-deadline",
            "alloc-timeout",
            "alloc-gateway",
            "alloc-refusal",
            "alloc-limit",
            "alloc-auth",
        ] {
            let root = tempfile::tempdir().unwrap();
            fs::write(root.path().join("input.media"), "media").unwrap();
            let executable = root.path().join("colab");
            fs::write(&executable, r#"#!/bin/sh
printf '%s\n' "$1" >> "$PUDU_FAKE_ROOT/commands"
case "$1" in
  new)
    printf '%s' "$3" > "$PUDU_FAKE_ROOT/new-session"
    printf '%s %s %s' "$COLAB_CLI_REQUEST_TIMEOUT" "$COLAB_CLI_ASSIGN_RETRIES" "$COLAB_CLI_RETRY_BACKOFF" > "$PUDU_FAKE_ROOT/new-env"
    case "$PUDU_TEST_PIPELINE_MODE" in
      cancel-alloc)
        touch "$PUDU_FAKE_ROOT/allocating"
        sleep 0.2
        touch "$PUDU_FAKE_ROOT/allocated" ;;
      alloc-deadline) sleep 30 ;;
      alloc-timeout)
        printf '%s\n' 'Traceback (most recent call last):' '  in _post_assignment' 'requests.exceptions.ReadTimeout: Read timed out. (read timeout=150)'
        exit 1 ;;
      alloc-gateway)
        printf '%s\n' '╭── Traceback ──╮' '│ except requests.exceptions.ReadTimeout: │' '╰────╯' \
          'ColabRequestError: Failed to issue request POST' 'https://colab.research.google.com/tun/m/assign: Gateway Timeout' >&2
        exit 1 ;;
      alloc-refusal) echo "[colab] Backend rejected accelerator 'T4'." >&2; exit 1 ;;
      alloc-limit) echo '[colab] Allocation refused (precondition failed).'; exit 1 ;;
      alloc-auth) echo '[colab] Authentication required.' >&2; exit 1 ;;
    esac ;;
  exec)
    script=$(cat)
    case "$script" in
      *PUDU_TRANSCRIPT_DURATION*) echo PUDU_TRANSCRIPT_DURATION=21600 ;;
      *)
        printf '%s' "$5" > "$PUDU_FAKE_ROOT/timeout"
        touch "$PUDU_FAKE_ROOT/transcribing"
        if [ "$PUDU_TEST_PIPELINE_MODE" = cancel ] || [ "$PUDU_TEST_PIPELINE_MODE" = cancel-url ]; then sleep 30; fi
        ;;
    esac ;;
  download)
    printf 'other file' > "$PUDU_FAKE_ROOT/input.txt"
    printf 'transcript\n' > "$5" ;;
  stop)
    [ "$2" = -s ] || exit 2
    printf '%s' "$3" > "$PUDU_FAKE_ROOT/stop-session"
    printf '%s %s %s' "$COLAB_CLI_REQUEST_TIMEOUT" "$COLAB_CLI_ASSIGN_RETRIES" "$COLAB_CLI_RETRY_BACKOFF" > "$PUDU_FAKE_ROOT/stop-env"
    case "$PUDU_TEST_PIPELINE_MODE" in
      alloc-*) echo 'Checking named session'; echo "[colab] Session '$3' not found." >&2 ;;
      stop-fails) echo 'cannot release runtime' >&2; exit 1 ;;
    esac ;;
esac
"#).unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
            let downloader = root.path().join("yt-dlp");
            fs::write(
                &downloader,
                r#"#!/bin/sh
while [ "$#" -gt 0 ]; do
  if [ "$1" = --output ]; then shift; template=$1; fi
  shift
done
file="${template%/*}/download.webm"
printf media > "$file"
printf '%s' "$file" > "$PUDU_FAKE_ROOT/downloaded-path"
printf '%s\n' "$file"
"#,
            )
            .unwrap();
            fs::set_permissions(&downloader, fs::Permissions::from_mode(0o755)).unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "job::tests::pipeline_cancels_cleans_up_and_publishes_without_overwriting",
                    "--nocapture",
                ])
                .env_remove("COLAB_CLI_REQUEST_TIMEOUT")
                .env_remove("COLAB_CLI_ASSIGN_RETRIES")
                .env_remove("COLAB_CLI_RETRY_BACKOFF")
                .env("PUDU_TEST_PIPELINE_MODE", mode)
                .env("PUDU_FAKE_ROOT", root.path())
                .env("PUDU_TRANSCRIPT_COLAB_PATH", executable)
                .env("PUDU_TRANSCRIPT_YT_DLP_PATH", downloader)
                .env("HOME", root.path())
                .env("USERPROFILE", root.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{mode}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    struct FakeSource {
        result: Result<PathBuf, String>,
    }

    impl SourceAdapter for FakeSource {
        fn prepare(
            &self,
            _source: &JobSource,
            _cancellation: &Cancellation,
            _emit: &mut dyn FnMut(JobEvent),
        ) -> Result<PreparedInput, String> {
            self.result.clone().map(PreparedInput::for_test)
        }
    }

    struct FakeTranscriber(Result<(), String>);

    impl TranscriberAdapter for FakeTranscriber {
        fn transcribe(
            &self,
            input: &PreparedInput,
            _model: WhisperModel,
            _language: TranscriptionLanguage,
            _cancellation: &Cancellation,
            emit: &mut dyn FnMut(JobEvent),
        ) -> Result<PathBuf, String> {
            emit(JobEvent::Stage(Stage::CleaningUp));
            self.0.clone().map(|()| input.output.clone())
        }
    }

    fn request() -> JobRequest {
        JobRequest {
            source: JobSource::Local(PathBuf::from("input.mp3")),
            model: WhisperModel::LargeV3Turbo,
            language: TranscriptionLanguage::SPANISH,
        }
    }

    #[test]
    fn successful_job_finishes_with_the_prepared_output() {
        let output = PathBuf::from("output.txt");
        let source = FakeSource {
            result: Ok(output.clone()),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Ok(())),
            &Cancellation::default(),
            &mut |event| {
                events.push(event);
            },
        );

        assert!(matches!(
            events.get(events.len() - 2),
            Some(JobEvent::Stage(Stage::Complete))
        ));
        assert!(matches!(events.last(), Some(JobEvent::Finished(Ok(path))) if path == &output));
    }

    #[test]
    fn transcription_failure_is_reported_after_cleanup() {
        let source = FakeSource {
            result: Ok(PathBuf::from("output.txt")),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Err("runtime failed".to_owned())),
            &Cancellation::default(),
            &mut |event| events.push(event),
        );

        assert!(matches!(
            events.first(),
            Some(JobEvent::Stage(Stage::CleaningUp))
        ));
        assert!(matches!(
            events.get(events.len() - 2),
            Some(JobEvent::Stage(Stage::Failed))
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "runtime failed")
        );
    }

    #[test]
    fn source_failure_does_not_start_the_transcriber() {
        let source = FakeSource {
            result: Err("source failed".to_owned()),
        };
        let mut events = Vec::new();

        run_with(
            &request(),
            &source,
            &FakeTranscriber(Ok(())),
            &Cancellation::default(),
            &mut |event| events.push(event),
        );

        assert_eq!(events.len(), 2);
        assert!(matches!(
            events.first(),
            Some(JobEvent::Stage(Stage::Failed))
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "source failed")
        );
    }
}
