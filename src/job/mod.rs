mod language;
mod process;
mod runtime;
mod source;
mod tools;

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;

pub use language::TranscriptionLanguage;
pub use process::Cancellation;
#[allow(
    unused_imports,
    reason = "Each frontend uses a different part of the link API"
)]
pub use source::{JobSource, LinkEntry, PLAYLIST_LIMIT, PlaylistInfo, ResolvedLink, resolve_link};

use runtime::ColabRuntime;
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

/// One source in a queue.
#[derive(Clone, Debug)]
pub struct QueueItem {
    pub source: JobSource,
    /// Cancelling it skips this source and lets the queue continue.
    pub skip: Cancellation,
}

impl QueueItem {
    pub fn new(source: JobSource) -> Self {
        Self {
            source,
            skip: Cancellation::default(),
        }
    }
}

/// Sources transcribed in order on one shared disposable runtime. Each source
/// is its own transcription job with its own transcript and outcome.
#[derive(Clone, Debug)]
pub struct QueueRequest {
    pub items: Vec<QueueItem>,
    pub model: WhisperModel,
    pub language: TranscriptionLanguage,
}

#[derive(Clone, Debug)]
pub enum QueueEvent {
    /// An event of the source at this position. Allocation and Whisper
    /// installation are reported by the source that waits for them.
    Item(usize, JobEvent),
    /// Runtime release: the `CleaningUp` stage, its log and any warning.
    Runtime(JobEvent),
    /// Every source has an outcome and the runtime was released.
    Finished,
}

impl JobEvent {
    /// Whether this event ends a transcription job.
    pub const fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Stage(Stage::Complete | Stage::Failed | Stage::Cancelled)
                | Self::Finished(_)
                | Self::Cancelled
        )
    }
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

/// Why a source could not be transcribed on an allocated runtime.
#[derive(Debug)]
enum Failure {
    /// Only this source failed. The runtime can take the next one.
    Item(String),
    /// The runtime cannot transcribe anything else.
    Runtime(String),
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self::Item(error)
    }
}

trait RuntimeAdapter {
    fn allocate(&mut self, emit: &mut dyn FnMut(JobEvent)) -> Result<(), String>;
    fn transcribe(
        &mut self,
        input: &PreparedInput,
        index: usize,
        model: WhisperModel,
        language: TranscriptionLanguage,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PathBuf, Failure>;
    /// Called once after the last source when `allocate` was called.
    fn release(&mut self, emit: &mut dyn FnMut(JobEvent));
}

/// Run one transcription job. The terminal events come after cleanup.
pub fn run(
    request: &JobRequest,
    cancellation: &Cancellation,
    mut emit: impl FnMut(JobEvent) + Send,
) {
    let queue = QueueRequest {
        items: vec![QueueItem::new(request.source.clone())],
        model: request.model,
        language: request.language,
    };
    run_queue(&queue, cancellation, single_job_events(&mut emit));
}

/// Adapt queue events of a one-source queue to the events of one job, holding
/// the terminal events until the runtime has been released.
fn single_job_events(emit: &mut impl FnMut(JobEvent)) -> impl FnMut(QueueEvent) + '_ {
    let mut terminal = Vec::new();
    move |event| match event {
        QueueEvent::Item(_, event) if event.is_terminal() => terminal.push(event),
        QueueEvent::Item(_, event) | QueueEvent::Runtime(event) => emit(event),
        QueueEvent::Finished => terminal.drain(..).for_each(&mut *emit),
    }
}

/// Transcribe every source of a queue on one disposable runtime. The next URL
/// source downloads while the current one transcribes. A source that fails is
/// reported and the queue continues; a runtime that cannot be allocated or
/// prepared fails every source that has not finished.
pub fn run_queue(
    request: &QueueRequest,
    cancellation: &Cancellation,
    mut emit: impl FnMut(QueueEvent) + Send,
) {
    let mut runtime = ColabRuntime::new();
    run_queue_with(
        request,
        &SystemSource,
        &mut runtime,
        cancellation,
        &mut emit,
    );
}

fn run_queue_with(
    request: &QueueRequest,
    source: &(dyn SourceAdapter + Sync),
    runtime: &mut dyn RuntimeAdapter,
    cancellation: &Cancellation,
    emit: &mut (dyn FnMut(QueueEvent) + Send),
) {
    let emit = Mutex::new(emit);
    let send = |event| (emit.lock().unwrap_or_else(PoisonError::into_inner))(event);
    let tokens: Vec<_> = request
        .items
        .iter()
        .map(|item| item.skip.joined(cancellation))
        .collect();
    // Stops preparing sources once the runtime cannot take them.
    let stop = Cancellation::default();
    let mut allocated = false;
    let mut runtime_failure: Option<String> = None;

    thread::scope(|scope| {
        // A rendezvous channel: at most one source waits, prepared, while
        // another transcribes, which bounds the temporary downloads to two.
        let (sender, receiver) = mpsc::sync_channel(0);
        let (tokens, stop, send) = (&tokens, &stop, &send);
        scope.spawn(move || {
            for (index, item) in request.items.iter().enumerate() {
                let preparation = tokens[index].joined(stop);
                let prepared = source.prepare(&item.source, &preparation, &mut |event| {
                    send(QueueEvent::Item(index, event));
                });
                if sender.send((index, prepared)).is_err() {
                    break;
                }
            }
        });

        for (index, prepared) in receiver {
            let token = &tokens[index];
            let emit = &mut |event| send(QueueEvent::Item(index, event));
            let outcome = match (prepared, &runtime_failure) {
                (Ok(mut input), None) => {
                    let outcome = transcribe_prepared(
                        &input,
                        index,
                        request,
                        runtime,
                        &mut allocated,
                        token,
                        emit,
                    );
                    if let Err(Failure::Runtime(error)) = &outcome {
                        runtime_failure = Some(error.clone());
                        stop.cancel();
                    }
                    if let Err(warning) = input.cleanup() {
                        emit(JobEvent::CleanupWarning(warning));
                    }
                    outcome.map_err(|(Failure::Item(error) | Failure::Runtime(error))| error)
                }
                (Ok(mut input), Some(error)) => {
                    if let Err(warning) = input.cleanup() {
                        emit(JobEvent::CleanupWarning(warning));
                    }
                    Err(error.clone())
                }
                (Err(_), Some(error)) => Err(error.clone()),
                (Err(error), None) => Err(error),
            };
            match outcome {
                Ok(path) => {
                    emit(JobEvent::Stage(Stage::Complete));
                    emit(JobEvent::Finished(Ok(path)));
                }
                Err(error) => fail(error, token, emit),
            }
        }
    });

    if allocated {
        send(QueueEvent::Runtime(JobEvent::Stage(Stage::CleaningUp)));
        runtime.release(&mut |event| send(QueueEvent::Runtime(event)));
    }
    send(QueueEvent::Finished);
}

fn transcribe_prepared(
    input: &PreparedInput,
    index: usize,
    request: &QueueRequest,
    runtime: &mut dyn RuntimeAdapter,
    allocated: &mut bool,
    cancellation: &Cancellation,
    emit: &mut dyn FnMut(JobEvent),
) -> Result<PathBuf, Failure> {
    cancellation.check()?;
    if !*allocated {
        *allocated = true;
        emit(JobEvent::Stage(Stage::Allocating));
        runtime.allocate(emit).map_err(Failure::Runtime)?;
    }
    cancellation.check()?;
    runtime.transcribe(
        input,
        index,
        request.model,
        request.language,
        cancellation,
        emit,
    )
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
    fn assert_queue_shares_the_runtime(root: &std::path::Path, first_fails: bool) {
        use std::fs;
        fs::write(root.join("second.media"), "media").unwrap();
        let request = QueueRequest {
            items: ["input.media", "second.media"]
                .map(|name| QueueItem::new(JobSource::Local(root.join(name))))
                .into(),
            model: WhisperModel::LargeV3,
            language: TranscriptionLanguage::SPANISH,
        };
        let mut events = Vec::new();
        run_queue(&request, &Cancellation::default(), |event| {
            events.push(event);
        });
        let commands = fs::read_to_string(root.join("commands")).unwrap();
        let count = |name: &str| commands.lines().filter(|line| *line == name).count();
        assert_eq!(
            [
                count("new"),
                count("install"),
                count("upload"),
                count("stop")
            ],
            [1, 1, 2, 1],
            "{commands}"
        );
        assert_eq!(commands.lines().last(), Some("stop"));
        // A failed transcription restarts the kernel before the next source.
        let restart = commands.lines().position(|line| line == "restart-kernel");
        let second_upload = commands
            .lines()
            .enumerate()
            .filter(|(_, line)| *line == "upload")
            .nth(1)
            .map(|(position, _)| position);
        assert_eq!(
            count("restart-kernel"),
            usize::from(first_fails),
            "{commands}"
        );
        if first_fails {
            assert_eq!(restart.map(|position| position + 1), second_upload);
        }
        let transcripts: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                QueueEvent::Item(index, JobEvent::Finished(Ok(path))) => {
                    Some((*index, path.clone()))
                }
                _ => None,
            })
            .collect();
        let expected = [(0, root.join("input-2.txt")), (1, root.join("second.txt"))];
        assert_eq!(transcripts, expected[usize::from(first_fails)..]);
        assert!(matches!(events.last(), Some(QueueEvent::Finished)));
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
            if mode.starts_with("queue") {
                let root = PathBuf::from(std::env::var_os("PUDU_FAKE_ROOT").unwrap());
                assert_queue_shares_the_runtime(&root, mode == "queue-exec-fails");
            } else {
                run_fake_pipeline_case(&mode);
            }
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
            "queue",
            "queue-exec-fails",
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
        case "$PUDU_TEST_PIPELINE_MODE:$script" in
          queue-exec-fails:*pudu-transcript_input-0.*) echo 'CUDA error' >&2; exit 1 ;;
        esac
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

    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Records what the fakes did, in order, across the preparing thread.
    #[derive(Clone, Default)]
    struct Journal(Arc<Mutex<Vec<String>>>);

    impl Journal {
        fn push(&self, entry: impl Into<String>) {
            self.0.lock().unwrap().push(entry.into());
        }
        fn entries(&self) -> Vec<String> {
            self.0.lock().unwrap().clone()
        }
        fn wait_for(&self, entry: &str) -> bool {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(5) {
                if self.entries().iter().any(|line| line == entry) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        }
    }

    /// Prepares `ok:<name>` sources and fails `fail:<reason>` ones.
    struct FakeSource(Journal);

    impl SourceAdapter for FakeSource {
        fn prepare(
            &self,
            source: &JobSource,
            cancellation: &Cancellation,
            _emit: &mut dyn FnMut(JobEvent),
        ) -> Result<PreparedInput, String> {
            let JobSource::Local(path) = source else {
                unreachable!()
            };
            let name = path.display().to_string();
            self.0.push(format!("prepare {name}"));
            cancellation.check()?;
            match name.split_once(':') {
                Some(("fail", reason)) => Err(reason.to_owned()),
                _ => Ok(PreparedInput::for_test(PathBuf::from(format!(
                    "{name}.txt"
                )))),
            }
        }
    }

    #[derive(Default)]
    struct FakeRuntime {
        journal: Journal,
        allocation: Option<String>,
        /// Item index → failure for that item.
        failures: Vec<(usize, Failure)>,
        /// Item index → a token to cancel while that item transcribes.
        cancel_during: Option<(usize, Cancellation)>,
        /// Item whose transcription waits for the next source to be prepared.
        overlap: Option<usize>,
    }

    impl RuntimeAdapter for FakeRuntime {
        fn allocate(&mut self, _emit: &mut dyn FnMut(JobEvent)) -> Result<(), String> {
            self.journal.push("allocate");
            self.allocation.clone().map_or(Ok(()), Err)
        }

        fn transcribe(
            &mut self,
            input: &PreparedInput,
            index: usize,
            _model: WhisperModel,
            _language: TranscriptionLanguage,
            cancellation: &Cancellation,
            emit: &mut dyn FnMut(JobEvent),
        ) -> Result<PathBuf, Failure> {
            self.journal.push(format!("transcribe {index}"));
            emit(JobEvent::Stage(Stage::Transcribing));
            if self.overlap == Some(index) {
                assert!(
                    self.journal.wait_for(&format!("prepare ok:{}", index + 1)),
                    "the next source was not prepared during transcription"
                );
            }
            if let Some((_, token)) = self.cancel_during.take_if(|(at, _)| *at == index) {
                token.cancel();
            }
            cancellation.check()?;
            if let Some(position) = self.failures.iter().position(|(at, _)| *at == index) {
                return Err(self.failures.remove(position).1);
            }
            Ok(input.output.clone())
        }

        fn release(&mut self, _emit: &mut dyn FnMut(JobEvent)) {
            self.journal.push("release");
        }
    }

    fn queue(names: &[&str]) -> QueueRequest {
        QueueRequest {
            items: names
                .iter()
                .map(|name| QueueItem::new(JobSource::Local(PathBuf::from(name))))
                .collect(),
            model: WhisperModel::LargeV3Turbo,
            language: TranscriptionLanguage::SPANISH,
        }
    }

    fn run_fake(
        request: &QueueRequest,
        runtime: &mut FakeRuntime,
        cancellation: &Cancellation,
    ) -> Vec<QueueEvent> {
        let mut events = Vec::new();
        let source = FakeSource(runtime.journal.clone());
        run_queue_with(request, &source, runtime, cancellation, &mut |event| {
            events.push(event);
        });
        events
    }

    /// Each item's terminal outcome: a transcript, an error, or "cancelled".
    fn outcomes(events: &[QueueEvent], count: usize) -> Vec<String> {
        (0..count)
            .map(|wanted| {
                let terminal: Vec<_> = events
                    .iter()
                    .filter_map(|event| match event {
                        QueueEvent::Item(index, event) if *index == wanted => Some(event),
                        _ => None,
                    })
                    .filter(|event| matches!(event, JobEvent::Finished(_) | JobEvent::Cancelled))
                    .collect();
                assert_eq!(terminal.len(), 1, "item {wanted}: {terminal:?}");
                match terminal[0] {
                    JobEvent::Finished(Ok(path)) => path.display().to_string(),
                    JobEvent::Finished(Err(error)) => format!("error: {error}"),
                    _ => "cancelled".to_owned(),
                }
            })
            .collect()
    }

    fn single(runtime: &mut FakeRuntime, name: &str) -> Vec<JobEvent> {
        let mut events = Vec::new();
        let mut emit = |event| events.push(event);
        let mut adapter = single_job_events(&mut emit);
        let source = FakeSource(runtime.journal.clone());
        run_queue_with(
            &queue(&[name]),
            &source,
            runtime,
            &Cancellation::default(),
            &mut |event| adapter(event),
        );
        drop(adapter);
        events
    }

    #[test]
    fn successful_job_finishes_with_the_prepared_output_after_cleanup() {
        let mut runtime = FakeRuntime::default();
        let events = single(&mut runtime, "ok:talk");
        let cleanup = events
            .iter()
            .position(|event| matches!(event, JobEvent::Stage(Stage::CleaningUp)))
            .unwrap();
        assert_eq!(cleanup, events.len() - 3);
        assert!(matches!(
            events[events.len() - 2],
            JobEvent::Stage(Stage::Complete)
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Ok(path))) if path == &PathBuf::from("ok:talk.txt"))
        );
        assert_eq!(
            runtime.journal.entries(),
            ["prepare ok:talk", "allocate", "transcribe 0", "release"]
        );
    }

    #[test]
    fn transcription_failure_is_reported_after_cleanup() {
        let mut runtime = FakeRuntime {
            failures: vec![(0, Failure::Item("runtime failed".to_owned()))],
            ..FakeRuntime::default()
        };
        let events = single(&mut runtime, "ok:talk");
        assert!(matches!(
            events[events.len() - 3],
            JobEvent::Stage(Stage::CleaningUp)
        ));
        assert!(matches!(
            events[events.len() - 2],
            JobEvent::Stage(Stage::Failed)
        ));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "runtime failed")
        );
    }

    #[test]
    fn source_failure_does_not_start_the_runtime() {
        let mut runtime = FakeRuntime::default();
        let events = single(&mut runtime, "fail:source failed");
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], JobEvent::Stage(Stage::Failed)));
        assert!(
            matches!(events.last(), Some(JobEvent::Finished(Err(error))) if error == "source failed")
        );
        assert_eq!(runtime.journal.entries(), ["prepare fail:source failed"]);
    }

    #[test]
    fn a_queue_shares_one_runtime_and_survives_a_failed_source() {
        let mut runtime = FakeRuntime {
            failures: vec![(2, Failure::Item("exec failed".to_owned()))],
            overlap: Some(0),
            ..FakeRuntime::default()
        };
        let request = queue(&["ok:0", "ok:1", "ok:2", "fail:gone", "ok:4"]);
        let events = run_fake(&request, &mut runtime, &Cancellation::default());
        assert_eq!(
            outcomes(&events, 5),
            [
                "ok:0.txt",
                "ok:1.txt",
                "error: exec failed",
                "error: gone",
                "ok:4.txt"
            ]
        );
        let journal = runtime.journal.entries();
        assert_eq!(journal.iter().filter(|line| *line == "allocate").count(), 1);
        assert_eq!(journal.last().map(String::as_str), Some("release"));
        assert!(matches!(events.last(), Some(QueueEvent::Finished)));
        assert!(matches!(
            events[events.len() - 2],
            QueueEvent::Runtime(JobEvent::Stage(Stage::CleaningUp))
        ));
    }

    #[test]
    fn a_runtime_failure_fails_every_unfinished_source() {
        for (allocation, failures) in [
            (Some("no GPU".to_owned()), vec![]),
            (None, vec![(0, Failure::Runtime("no GPU".to_owned()))]),
        ] {
            let mut runtime = FakeRuntime {
                allocation,
                failures,
                ..FakeRuntime::default()
            };
            let request = queue(&["ok:0", "ok:1", "ok:2"]);
            let events = run_fake(&request, &mut runtime, &Cancellation::default());
            assert_eq!(outcomes(&events, 3), ["error: no GPU"; 3]);
            let journal = runtime.journal.entries();
            assert!(!journal.iter().any(|line| line == "transcribe 1"));
            assert_eq!(journal.last().map(String::as_str), Some("release"));
        }
    }

    #[test]
    fn a_skipped_source_is_cancelled_and_the_queue_continues() {
        let request = queue(&["ok:0", "ok:1", "ok:2"]);
        let mut runtime = FakeRuntime {
            cancel_during: Some((1, request.items[1].skip.clone())),
            ..FakeRuntime::default()
        };
        let events = run_fake(&request, &mut runtime, &Cancellation::default());
        assert_eq!(outcomes(&events, 3), ["ok:0.txt", "cancelled", "ok:2.txt"]);

        let request = queue(&["ok:0", "ok:1"]);
        request.items[0].skip.cancel();
        let mut runtime = FakeRuntime::default();
        let events = run_fake(&request, &mut runtime, &Cancellation::default());
        assert_eq!(outcomes(&events, 2), ["cancelled", "ok:1.txt"]);
    }

    #[test]
    fn cancelling_the_queue_cancels_every_unfinished_source_and_releases_once() {
        let cancellation = Cancellation::default();
        let mut runtime = FakeRuntime {
            cancel_during: Some((1, cancellation.clone())),
            ..FakeRuntime::default()
        };
        let request = queue(&["ok:0", "ok:1", "ok:2"]);
        let events = run_fake(&request, &mut runtime, &cancellation);
        assert_eq!(outcomes(&events, 3), ["ok:0.txt", "cancelled", "cancelled"]);
        let journal = runtime.journal.entries();
        assert!(!journal.iter().any(|line| line == "transcribe 2"));
        assert_eq!(journal.iter().filter(|line| *line == "release").count(), 1);
    }
}
