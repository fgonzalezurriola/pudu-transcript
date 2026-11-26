use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use super::source::{self, PreparedInput};
use super::{Cancellation, process, tools};
use super::{Failure, JobEvent, RuntimeAdapter, Stage, TranscriptionLanguage, WhisperModel};

pub(super) const COLAB_ENV: &str = "PUDU_TRANSCRIPT_COLAB_PATH";
const LANGUAGE_MARKER: &str = "PUDU_TRANSCRIPT_LANGUAGE=";

// Colab can hold an assign request for several minutes before it answers with
// a runtime. A shorter timeout gave up on assignments that arrived later and
// left an unnamed T4 running (.scratch/colab-gpu-allocation/issues/02).
const ALLOCATION_REQUEST_TIMEOUT: u64 = 300;
const ALLOCATION_RETRIES: u32 = 1;
const ALLOCATION_BACKOFF: u64 = 10;
const ALLOCATION_HEADROOM: u64 = 50;
const ALLOCATION_TIMEOUT_MESSAGE: &str = "Timed out waiting for Colab to confirm a T4 runtime. Check active Colab sessions before trying again.";
const ALLOCATION_GATEWAY_MESSAGE: &str = "Colab's allocation service is temporarily unavailable. Check active Colab sessions before trying again.";

fn allocation_deadline() -> Duration {
    // One initial GET, one POST, and a recovery GET and POST for each retry.
    let requests = 2 + 2 * u64::from(ALLOCATION_RETRIES);
    let backoff = ALLOCATION_BACKOFF * (2_u64.pow(ALLOCATION_RETRIES) - 1);
    Duration::from_secs(requests * ALLOCATION_REQUEST_TIMEOUT + backoff + ALLOCATION_HEADROOM)
}

pub(super) fn is_available() -> bool {
    tools::is_available("colab", COLAB_ENV, "version")
}

/// `colab whoami` prints the cached identity. Without credentials it starts
/// the copy-paste OAuth flow, which fails on the closed stdin instead of
/// waiting for a code, so this never needs a person.
pub(super) fn check_authentication() -> Result<(), String> {
    colab(
        &["whoami"],
        None,
        &Cancellation::default(),
        Duration::from_mins(1),
    )
    .map(drop)
}

/// The shell command a person runs once to authenticate the Colab CLI.
pub(super) fn authentication_command() -> Option<String> {
    colab_shell_command("whoami")
}

fn colab_shell_command(operation: &str) -> Option<String> {
    let mut command = tools::command("colab", COLAB_ENV).ok()?;
    command.arg(operation);
    let words = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|word| {
            let word = word.to_string_lossy();
            if word
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "/._-:".contains(ch))
            {
                word.into_owned()
            } else if cfg!(windows) {
                format!("'{}'", word.replace('\'', "''"))
            } else {
                format!("'{}'", word.replace('\'', "'\\''"))
            }
        });
    Some(words.collect::<Vec<_>>().join(" "))
}

/// One disposable Colab runtime, shared by every source in a run. It is
/// allocated once, installs Whisper before the first transcription, keeps the
/// loaded model in the kernel, and is released once.
pub(super) struct ColabRuntime {
    session: String,
    allocation_uncertain: bool,
    whisper_installed: bool,
    /// A transcription was interrupted or failed and may still occupy the
    /// kernel, so the next source restarts it first.
    kernel_busy: bool,
}

impl ColabRuntime {
    pub(super) fn new() -> Self {
        Self {
            session: session_name(),
            allocation_uncertain: false,
            whisper_installed: false,
            kernel_busy: false,
        }
    }
}

impl RuntimeAdapter for ColabRuntime {
    fn allocate(&mut self, emit: &mut dyn FnMut(JobEvent)) -> Result<(), String> {
        match allocate(&self.session) {
            Ok(output) => {
                emit(JobEvent::Log(short_output("T4 runtime ready", &output)));
                Ok(())
            }
            Err(failure) => {
                self.allocation_uncertain = failure.uncertain;
                Err(failure.message)
            }
        }
    }

    fn transcribe(
        &mut self,
        prepared: &PreparedInput,
        index: usize,
        model: WhisperModel,
        language: TranscriptionLanguage,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PathBuf, Failure> {
        run_pipeline(self, prepared, index, model, language, cancellation, emit)
    }

    fn release(&mut self, emit: &mut dyn FnMut(JobEvent)) {
        let session = &self.session;
        match colab_output(
            &["stop", "-s", session],
            None,
            &Cancellation::default(),
            Duration::from_secs(90),
        ) {
            Ok(output) if reports_missing_session(&output, session) => {
                if self.allocation_uncertain {
                    let inspection = colab_shell_command("sessions").map_or_else(
                        || "Inspect active runtimes in Colab's session manager.".to_owned(),
                        |command| format!(
                            "Run `{command}` to inspect active sessions. Use Colab's session manager to check for an unnamed runtime."
                        ),
                    );
                    emit(JobEvent::CleanupWarning(format!(
                        "Colab never confirmed the runtime, so its release could not be confirmed. {inspection}"
                    )));
                }
            }
            Ok(output) => emit(JobEvent::Log(short_output(
                "Runtime released",
                &successful_output(&output),
            ))),
            Err(error) => emit(JobEvent::CleanupWarning(format!(
                "Cleanup warning: {error}. Run `colab stop -s {session}` if the session still exists."
            ))),
        }
    }
}

struct AllocationFailure {
    message: String,
    uncertain: bool,
}

fn allocate(session: &str) -> Result<String, AllocationFailure> {
    let environment = [
        (
            "COLAB_CLI_REQUEST_TIMEOUT",
            ALLOCATION_REQUEST_TIMEOUT.to_string(),
        ),
        ("COLAB_CLI_ASSIGN_RETRIES", ALLOCATION_RETRIES.to_string()),
        ("COLAB_CLI_RETRY_BACKOFF", ALLOCATION_BACKOFF.to_string()),
    ];
    let definite_failure = |message| AllocationFailure {
        message,
        uncertain: false,
    };
    let mut command =
        tools::command_with_env("colab", COLAB_ENV, &environment).map_err(definite_failure)?;
    command.args(["new", "-s", session, "--gpu", "T4"]);
    let deadline = allocation_deadline();
    #[cfg(test)]
    let deadline = if std::env::var("PUDU_TEST_PIPELINE_MODE").as_deref() == Ok("alloc-deadline") {
        Duration::from_millis(200)
    } else {
        deadline
    };

    // Let allocation persist the named session before honoring cancellation.
    let output =
        process::run(&mut command, None, &Cancellation::default(), deadline).map_err(|error| {
            if error.starts_with("Process timed out after ") {
                allocation_timeout()
            } else {
                definite_failure(format!("colab new: {error}"))
            }
        })?;
    if output.status.success() {
        return Ok(successful_output(&output));
    }

    Err(classify_allocation_failure(&output))
}

fn allocation_timeout() -> AllocationFailure {
    AllocationFailure {
        message: ALLOCATION_TIMEOUT_MESSAGE.to_owned(),
        uncertain: true,
    }
}

fn classify_allocation_failure(output: &std::process::Output) -> AllocationFailure {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let diagnostics = [terminal_diagnostic(&stderr), terminal_diagnostic(&stdout)];
    let lines = || {
        diagnostics
            .iter()
            .flat_map(|text| text.lines().rev().map(str::trim))
            .filter(|line| is_exception_detail(line))
    };
    let refusal_or_auth = lines().find(|line| {
        let lower = line.to_ascii_lowercase();
        [
            "backend rejected accelerator",
            "allocation refused",
            "too many assignments",
            "usage limit",
            "usage or capacity",
            "authentication",
            "not authenticated",
            "unauthorized",
            "credentials",
            "refresherror",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
    });
    let message = if let Some(message) = refusal_or_auth {
        message.to_owned()
    } else if lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        lower.contains("readtimeout") || lower.contains("read timed out")
    }) {
        return allocation_timeout();
    } else if lines().any(|line| {
        let lower = line.to_ascii_lowercase();
        ["bad gateway", "service unavailable", "gateway timeout"]
            .iter()
            .any(|reason| lower.contains(reason))
            || lower
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|word| matches!(word, "502" | "503" | "504"))
    }) {
        return AllocationFailure {
            message: ALLOCATION_GATEWAY_MESSAGE.to_owned(),
            uncertain: true,
        };
    } else {
        lines().find(|line| is_exception_detail(line)).map_or_else(
            || format!("Colab allocation failed ({}).", output.status),
            str::to_owned,
        )
    };
    AllocationFailure {
        message,
        uncertain: false,
    }
}

fn terminal_diagnostic(text: &str) -> &str {
    // Rich prints the final exception after the last box. Ignore source lines
    // inside the box, which can mention timeouts even for other failures.
    if let Some((_, terminal)) = text.rsplit_once('╯') {
        return terminal.trim();
    }
    if text.contains("Traceback (most recent call last)") {
        return text
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| is_exception_detail(line))
            .unwrap_or_default();
    }
    text.trim()
}

fn is_exception_detail(line: &str) -> bool {
    !line.is_empty() && !line.starts_with("[PYI-")
}

fn reports_missing_session(output: &std::process::Output, session: &str) -> bool {
    [&output.stdout, &output.stderr].into_iter().any(|stream| {
        String::from_utf8_lossy(stream).lines().any(|line| {
            line.contains("Session ") && line.contains(session) && line.contains("not found")
        })
    })
}

fn run_pipeline(
    runtime: &mut ColabRuntime,
    request: &PreparedInput,
    index: usize,
    model: WhisperModel,
    language: TranscriptionLanguage,
    cancellation: &Cancellation,
    emit: &mut dyn FnMut(JobEvent),
) -> Result<PathBuf, Failure> {
    let session = runtime.session.as_str();
    if std::mem::take(&mut runtime.kernel_busy) {
        restart_kernel(session, emit);
    }
    let extension = request
        .input
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.chars().all(|ch| ch.is_ascii_alphanumeric()))
        .unwrap_or("media");
    let remote_input = &format!("/content/pudu-transcript_input-{index}.{extension}");
    let remote_output = &format!("/content/pudu-transcript_transcript-{index}.txt");
    emit(JobEvent::Stage(Stage::Uploading));
    let input = tools::path_for_colab(&request.input)?;
    let output = colab(
        &["upload", "-s", session, &input, remote_input],
        None,
        cancellation,
        Duration::from_hours(1),
    )?;
    emit(JobEvent::Log(short_output("Media uploaded", &output)));

    let media_seconds = probe_duration(session, remote_input, cancellation).ok();
    if let Some(media_seconds) = media_seconds {
        let estimate = model.estimate(media_seconds);
        emit(JobEvent::Estimate(estimate));
        emit(JobEvent::Log(format!(
            "Estimated transcription time: ~{} for {} of media",
            format_time(estimate.processing_seconds),
            format_time(estimate.media_seconds)
        )));
    }

    if !runtime.whisper_installed {
        emit(JobEvent::Stage(Stage::Installing));
        let output = colab(
            &["install", "-s", session, "openai-whisper"],
            None,
            cancellation,
            Duration::from_mins(20),
        )
        .map_err(Failure::Runtime)?;
        runtime.whisper_installed = true;
        emit(JobEvent::Log(short_output("Whisper ready", &output)));
    }

    emit(JobEvent::Stage(Stage::Transcribing));
    let script = transcription_script(remote_input, remote_output, model, language);
    let timeout = transcription_timeout(model, media_seconds);
    let timeout_argument = timeout.as_secs().to_string();
    let output = colab(
        &["exec", "-s", session, "--timeout", &timeout_argument],
        Some(&script),
        cancellation,
        timeout + Duration::from_mins(2),
    );
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            // A skipped, timed-out or failed transcription can leave the kernel
            // busy, which would stall the next source.
            runtime.kernel_busy = true;
            return Err(Failure::Item(error));
        }
    };
    emit(JobEvent::Log(short_output(
        "Transcription finished",
        &output,
    )));
    if let Some(message) = language_report(&output, language) {
        emit(JobEvent::Log(message));
    }

    emit(JobEvent::Stage(Stage::Downloading));
    let directory = request
        .output
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let staged = tempfile::Builder::new()
        .prefix(".pudu-transcript-")
        .suffix(".txt")
        .tempfile_in(directory)
        .map_err(|error| format!("Could not stage transcript: {error}"))?;
    let output_path = tools::path_for_colab(staged.path())?;
    let output = colab(
        &["download", "-s", session, remote_output, &output_path],
        None,
        cancellation,
        Duration::from_mins(10),
    )?;
    emit(JobEvent::Log(short_output(
        "Transcript saved locally",
        &output,
    )));
    cancellation.check()?;
    std::fs::read_to_string(staged.path())
        .map_err(|error| format!("Invalid transcript: {error}"))?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| format!("Could not flush transcript: {error}"))?;
    Ok(source::publish(staged, &request.output)?)
}

fn restart_kernel(session: &str, emit: &mut dyn FnMut(JobEvent)) {
    let result = colab(
        &["restart-kernel", "-s", session],
        None,
        &Cancellation::default(),
        Duration::from_mins(2),
    );
    emit(JobEvent::Log(match result {
        Ok(_) => "Restarted the Colab kernel after an interrupted transcription".to_owned(),
        Err(error) => format!("Could not restart the Colab kernel: {error}"),
    }));
}

fn transcription_timeout(model: WhisperModel, media_seconds: Option<f64>) -> Duration {
    // Three times the estimate plus ten minutes to load the model and absorb
    // GPU contention. Unknown/invalid durations get a conservative eight hours.
    let seconds = media_seconds
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
        .map_or(8.0 * 3600.0, |seconds| {
            model.estimate(seconds).processing_seconds * 3.0 + 600.0
        });
    Duration::from_secs_f64(seconds.ceil().clamp(600.0, 7.0 * 86400.0))
}

fn colab(
    args: &[&str],
    stdin: Option<&str>,
    cancellation: &Cancellation,
    timeout: Duration,
) -> Result<String, String> {
    colab_output(args, stdin, cancellation, timeout).map(|output| successful_output(&output))
}

fn colab_output(
    args: &[&str],
    stdin: Option<&str>,
    cancellation: &Cancellation,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let mut command = tools::command("colab", COLAB_ENV)?;
    command.args(args);
    let output = process::run(&mut command, stdin, cancellation, timeout).map_err(|error| {
        format!(
            "colab {}: {error}",
            args.first().copied().unwrap_or_default()
        )
    })?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(command_failure(
            &format!("colab {}", args.join(" ")),
            &output,
        ))
    }
}

fn successful_output(output: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.trim().is_empty() {
        String::from_utf8_lossy(&output.stderr).trim().to_owned()
    } else {
        stdout.trim().to_owned()
    }
}

fn command_failure(name: &str, output: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let code = output
        .status
        .code()
        .map_or_else(|| "signal".to_owned(), |code| code.to_string());
    format!(
        "`{name}` failed ({code}): {}",
        if stderr.is_empty() { stdout } else { stderr }
    )
}

/// The language Whisper used, as reported by the transcription script.
fn language_report(output: &str, requested: TranscriptionLanguage) -> Option<String> {
    let used = output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(LANGUAGE_MARKER))?;
    Some(if requested.code().is_none() {
        format!("Detected language: {used}")
    } else {
        format!("Transcript language: {used}")
    })
}

fn transcription_script(
    input: &str,
    output: &str,
    model: WhisperModel,
    language: TranscriptionLanguage,
) -> String {
    let model = model.identifier();
    // Whisper detects the language from the first 30 seconds when it is None.
    let language_argument = language
        .code()
        .map_or_else(|| "None".to_owned(), |code| format!("{code:?}"));
    let language_label = language.identifier();
    // The kernel outlives each `colab exec`, so later sources in the same run
    // reuse the loaded model instead of loading it again.
    format!(
        r#"
from pathlib import Path
import torch
import whisper

models = globals().setdefault("_pudu_transcript_models", {{}})
if {model:?} not in models:
    print("Loading model: {model}", flush=True)
    if not torch.cuda.is_available():
        raise RuntimeError("The requested Colab runtime has no GPU")
    print("GPU:", torch.cuda.get_device_name(0), flush=True)
    models.clear()
    models[{model:?}] = whisper.load_model({model:?}, device="cuda")
else:
    print("Reusing loaded model: {model}", flush=True)
model = models[{model:?}]
print("Transcribing audio, language: {language_label}", flush=True)
try:
    result = model.transcribe({input:?}, language={language_argument}, fp16=True, verbose=True)
finally:
    Path({input:?}).unlink(missing_ok=True)
Path({output:?}).write_text(result["text"].strip() + "\n", encoding="utf-8")
print("{LANGUAGE_MARKER}" + result["language"], flush=True)
print("Transcript ready", flush=True)
"#
    )
}

fn probe_duration(session: &str, input: &str, cancellation: &Cancellation) -> Result<f64, String> {
    let script = format!(
        r#"
import json
import subprocess

result = subprocess.run(
    ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "json", {input:?}],
    check=True,
    capture_output=True,
    text=True,
)
print("PUDU_TRANSCRIPT_DURATION=" + str(float(json.loads(result.stdout)["format"]["duration"])))
"#
    );
    let output = colab(
        &["exec", "-s", session, "--timeout", "60"],
        Some(&script),
        cancellation,
        Duration::from_secs(90),
    )?;
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("PUDU_TRANSCRIPT_DURATION="))
        .ok_or_else(|| "ffprobe did not return a media duration".to_owned())?
        .parse::<f64>()
        .map_err(|error| format!("Could not parse the media duration: {error}"))
}

fn session_name() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    format!("pudu-transcript-{timestamp}-{}", std::process::id())
}

fn short_output(label: &str, output: &str) -> String {
    if output.is_empty() {
        return label.to_owned();
    }
    let mut message = String::new();
    let excerpt = output.lines().last().unwrap_or(output);
    let _ = write!(message, "{label}: {excerpt}");
    message
}

pub(super) fn format_time(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{seconds:.0}s")
    } else if seconds < 3_600.0 {
        format!("{:.1}m", seconds / 60.0)
    } else {
        let hours = (seconds / 3_600.0).floor();
        let minutes = ((seconds % 3_600.0) / 60.0).floor();
        format!("{hours:.0}h {minutes:.0}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_fallback_keeps_the_exception_above_the_pyinstaller_footer() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt as _;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt as _;

        let output = std::process::Output {
            status: std::process::ExitStatus::from_raw(if cfg!(unix) { 256 } else { 1 }),
            stdout: Vec::new(),
            stderr: concat!(
                "╭── Traceback ──╮\n",
                "│ in main       │\n",
                "╰───────────────╯\n",
                "SomeError: detail\n",
                "[PYI-503:ERROR] Failed to execute script 'colab_entry' due to unhandled exception!\n",
            )
            .as_bytes()
            .to_vec(),
        };

        assert_eq!(
            classify_allocation_failure(&output).message,
            "SomeError: detail"
        );
    }

    #[test]
    fn allocation_deadline_covers_requests_backoff_and_headroom() {
        assert_eq!(allocation_deadline(), Duration::from_mins(21));
    }

    #[test]
    fn six_hour_media_has_time_for_each_supported_model() {
        for model in [WhisperModel::LargeV3, WhisperModel::LargeV3Turbo] {
            let budget = transcription_timeout(model, Some(21600.0)).as_secs_f64();
            assert!(budget >= model.estimate(21600.0).processing_seconds * 3.0 + 600.0);
            assert!(budget > 600.0);
        }
    }

    /// Runs two generated scripts in one Python namespace, as the Colab kernel
    /// does, with stand-ins for torch and Whisper. Skipped without `python3`.
    /// The scripts target Colab's Linux kernel, so Windows, whose Python writes
    /// CRLF and backslash paths, skips it too.
    #[cfg(unix)]
    #[test]
    fn later_sources_reuse_the_model_loaded_in_the_kernel() {
        let Ok(python) = std::process::Command::new("python3")
            .arg("--version")
            .output()
        else {
            return;
        };
        if !python.status.success() {
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let path = |name: &str| directory.path().join(name).display().to_string();
        let scripts: Vec<_> = (0..2)
            .map(|index| {
                std::fs::write(path(&format!("in-{index}.mp3")), "media").unwrap();
                transcription_script(
                    &path(&format!("in-{index}.mp3")),
                    &path(&format!("out-{index}.txt")),
                    WhisperModel::LargeV3Turbo,
                    TranscriptionLanguage::DETECT,
                )
            })
            .collect();
        let harness = r#"
import json, sys, types
loads = []
class Model:
    def transcribe(self, path, language, fp16, verbose):
        return {"text": " hola " + path.rsplit("/", 1)[-1] + " ", "language": "es"}
whisper = types.ModuleType("whisper")
whisper.load_model = lambda name, device: loads.append(name) or Model()
torch = types.ModuleType("torch")
torch.cuda = types.SimpleNamespace(is_available=lambda: True, get_device_name=lambda index: "T4")
sys.modules.update(whisper=whisper, torch=torch)
kernel = {}
for script in json.loads(sys.stdin.read()):
    exec(script, kernel)
print("LOADS=" + ",".join(loads))
"#;
        let mut child = std::process::Command::new("python3")
            .args(["-I", "-c", harness])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(
            child.stdin.as_mut().unwrap(),
            serde_json::to_string(&scripts).unwrap().as_bytes(),
        )
        .unwrap();
        let output = child.wait_with_output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        assert!(stdout.contains("LOADS=large-v3-turbo\n"), "{stdout}");
        assert!(
            stdout.contains("Reusing loaded model: large-v3-turbo"),
            "{stdout}"
        );
        assert_eq!(
            language_report(&stdout, TranscriptionLanguage::DETECT).as_deref(),
            Some("Detected language: es")
        );
        for index in 0..2 {
            assert!(!directory.path().join(format!("in-{index}.mp3")).exists());
            assert_eq!(
                std::fs::read_to_string(path(&format!("out-{index}.txt"))).unwrap(),
                format!("hola in-{index}.mp3\n")
            );
        }
    }

    #[test]
    fn the_script_passes_the_chosen_language_to_whisper() {
        let fixed = transcription_script(
            "/content/in.mp3",
            "/content/out.txt",
            WhisperModel::LargeV3Turbo,
            TranscriptionLanguage::from_identifier("en").unwrap(),
        );
        assert!(fixed.contains(r#"language="en", fp16=True"#));
        let detected = transcription_script(
            "/content/in.mp3",
            "/content/out.txt",
            WhisperModel::LargeV3Turbo,
            TranscriptionLanguage::DETECT,
        );
        assert!(detected.contains("language=None, fp16=True"));
        assert!(detected.contains(LANGUAGE_MARKER));
    }

    #[test]
    fn the_used_language_is_reported() {
        let output = "segment\nPUDU_TRANSCRIPT_LANGUAGE=en\nTranscript ready";
        assert_eq!(
            language_report(output, TranscriptionLanguage::DETECT).as_deref(),
            Some("Detected language: en")
        );
        assert_eq!(
            language_report(output, TranscriptionLanguage::SPANISH).as_deref(),
            Some("Transcript language: en")
        );
        assert_eq!(
            language_report("Transcript ready", TranscriptionLanguage::DETECT),
            None
        );
    }

    #[test]
    fn unknown_and_invalid_durations_use_a_conservative_budget() {
        for duration in [None, Some(f64::NAN), Some(-1.0), Some(f64::INFINITY)] {
            assert_eq!(
                transcription_timeout(WhisperModel::LargeV3, duration),
                Duration::from_hours(8)
            );
        }
    }
}
