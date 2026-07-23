use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use super::source::PreparedInput;
use super::tools;
use super::{JobEvent, Stage, TranscriberAdapter, WhisperModel};

const COLAB_ENV: &str = "PUDU_TRANSCRIPT_COLAB_PATH";

pub(super) fn is_available() -> bool {
    tools::is_available("colab", COLAB_ENV, "version")
}

pub(super) struct ColabTranscriber;

impl TranscriberAdapter for ColabTranscriber {
    fn transcribe(
        &self,
        prepared: &PreparedInput,
        model: WhisperModel,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<(), String> {
        let session = session_name();
        let extension = prepared
            .input
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("media");
        let remote_input = format!("/content/pudu-transcript_input.{extension}");
        let remote_output = "/content/pudu-transcript_transcript.txt";
        let result = run_pipeline(
            prepared,
            model,
            &session,
            &remote_input,
            remote_output,
            emit,
        );

        emit(JobEvent::Stage(Stage::CleaningUp));
        match colab(&["stop", "-s", &session], None) {
            Ok(output) => emit(JobEvent::Log(short_output("Runtime released", &output))),
            Err(error) => emit(JobEvent::Log(format!(
                "Cleanup warning: {error}. Run `colab stop -s {session}` if the session still exists."
            ))),
        }
        result
    }
}

fn run_pipeline(
    request: &PreparedInput,
    model: WhisperModel,
    session: &str,
    remote_input: &str,
    remote_output: &str,
    emit: &mut dyn FnMut(JobEvent),
) -> Result<(), String> {
    emit(JobEvent::Stage(Stage::Allocating));
    let output = colab(&["new", "-s", session, "--gpu", "T4"], None)?;
    emit(JobEvent::Log(short_output("T4 runtime ready", &output)));

    emit(JobEvent::Stage(Stage::Uploading));
    let input = path_text(&request.input)?;
    let output = colab(&["upload", "-s", session, input, remote_input], None)?;
    emit(JobEvent::Log(short_output("Media uploaded", &output)));

    if let Ok(media_seconds) = probe_duration(session, remote_input) {
        let estimate = model.estimate(media_seconds);
        emit(JobEvent::Estimate(estimate));
        emit(JobEvent::Log(format!(
            "Estimated transcription time: ~{} for {} of media",
            format_time(estimate.processing_seconds),
            format_time(estimate.media_seconds)
        )));
    }

    emit(JobEvent::Stage(Stage::Installing));
    let output = colab(&["install", "-s", session, "openai-whisper"], None)?;
    emit(JobEvent::Log(short_output("Whisper ready", &output)));

    emit(JobEvent::Stage(Stage::Transcribing));
    let script = transcription_script(remote_input, remote_output, model);
    let output = colab(&["exec", "-s", session, "--timeout", "600"], Some(&script))?;
    emit(JobEvent::Log(short_output(
        "Transcription finished",
        &output,
    )));

    emit(JobEvent::Stage(Stage::Downloading));
    let output_path = path_text(&request.output)?;
    let output = colab(
        &["download", "-s", session, remote_output, output_path],
        None,
    )?;
    emit(JobEvent::Log(short_output(
        "Transcript saved locally",
        &output,
    )));
    Ok(())
}

fn colab(args: &[&str], stdin: Option<&str>) -> Result<String, String> {
    let mut command = tools::command("colab", COLAB_ENV)?;
    let mut child = command
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start `colab`: {error}"))?;

    if let Some(contents) = stdin {
        child
            .stdin
            .take()
            .ok_or_else(|| "Could not open the Colab command input".to_owned())?
            .write_all(contents.as_bytes())
            .map_err(|error| format!("Could not send the remote script: {error}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|error| format!("Could not wait for `colab`: {error}"))?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Ok(if stdout.is_empty() { stderr } else { stdout })
    } else {
        Err(command_failure(
            &format!("colab {}", args.join(" ")),
            &output,
        ))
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

fn transcription_script(input: &str, output: &str, model: WhisperModel) -> String {
    let model = model.identifier();
    format!(
        r#"
from pathlib import Path
import torch
import whisper

print("Loading model: {model}", flush=True)
device = "cuda" if torch.cuda.is_available() else "cpu"
if device != "cuda":
    raise RuntimeError("The requested Colab runtime has no GPU")
print("GPU:", torch.cuda.get_device_name(0), flush=True)
model = whisper.load_model({model:?}, device=device)
print("Transcribing Spanish audio...", flush=True)
result = model.transcribe({input:?}, language="es", fp16=True, verbose=True)
Path({output:?}).write_text(result["text"].strip() + "\n", encoding="utf-8")
print("Transcript ready", flush=True)
"#
    )
}

fn probe_duration(session: &str, input: &str) -> Result<f64, String> {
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
    let output = colab(&["exec", "-s", session, "--timeout", "60"], Some(&script))?;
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

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("The path is not valid UTF-8: {}", path.display()))
}
