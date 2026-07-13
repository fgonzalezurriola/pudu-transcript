use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::tools;

const COLAB_ENV: &str = "SONDA_COLAB_PATH";
const YT_DLP_ENV: &str = "SONDA_YT_DLP_PATH";
const DENO_ENV: &str = "SONDA_DENO_PATH";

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
}

impl Stage {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::DownloadingSource => "Downloading source",
            Self::Allocating => "Allocating T4",
            Self::Uploading => "Uploading media",
            Self::Installing => "Preparing Whisper",
            Self::Transcribing => "Transcribing",
            Self::Downloading => "Downloading transcript",
            Self::CleaningUp => "Releasing runtime",
            Self::Complete => "Complete",
            Self::Failed => "Needs attention",
        }
    }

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
            Self::Complete | Self::Failed => 100,
        }
    }
}

#[derive(Clone, Debug)]
pub enum JobEvent {
    Stage(Stage),
    Log(String),
    Estimate(TimeEstimate),
    Finished(Result<PathBuf, String>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeEstimate {
    pub media_seconds: f64,
    pub processing_seconds: f64,
}

#[derive(Clone, Debug)]
pub enum JobSource {
    Local(PathBuf),
    Url(String),
}

#[derive(Clone, Debug)]
pub struct JobRequest {
    pub source: JobSource,
    pub model: String,
}

struct PreparedInput {
    input: PathBuf,
    output: PathBuf,
    temporary_directory: Option<PathBuf>,
}

pub fn colab_is_available() -> bool {
    tools::is_available("colab", COLAB_ENV, "version")
}

pub fn yt_dlp_is_available() -> bool {
    tools::is_available("yt-dlp", YT_DLP_ENV, "--version")
}

pub fn deno_is_available() -> bool {
    tools::is_available("deno", DENO_ENV, "--version")
}

pub fn run_job(request: &JobRequest, mut emit: impl FnMut(JobEvent)) {
    let prepared = match prepare_input(&request.source, &mut emit) {
        Ok(prepared) => prepared,
        Err(error) => {
            emit(JobEvent::Stage(Stage::Failed));
            emit(JobEvent::Finished(Err(error)));
            return;
        }
    };

    let session = session_name();
    let extension = prepared
        .input
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("media");
    let remote_input = format!("/content/sonda_input.{extension}");
    let remote_output = "/content/sonda_transcript.txt";
    let result = run_pipeline(
        &prepared,
        &request.model,
        &session,
        &remote_input,
        remote_output,
        &mut emit,
    );

    emit(JobEvent::Stage(Stage::CleaningUp));
    match colab(&["stop", "-s", &session], None) {
        Ok(output) => emit(JobEvent::Log(short_output("Runtime released", &output))),
        Err(error) => emit(JobEvent::Log(format!(
            "Cleanup warning: {error}. Run `colab stop -s {session}` if the session still exists."
        ))),
    }

    if let Some(directory) = prepared.temporary_directory
        && let Err(error) = fs::remove_dir_all(&directory)
    {
        emit(JobEvent::Log(format!(
            "Temporary-file cleanup warning for {}: {error}",
            directory.display()
        )));
    }

    match result {
        Ok(()) => {
            emit(JobEvent::Stage(Stage::Complete));
            emit(JobEvent::Finished(Ok(prepared.output)));
        }
        Err(error) => {
            emit(JobEvent::Stage(Stage::Failed));
            emit(JobEvent::Finished(Err(error)));
        }
    }
}

fn prepare_input(
    source: &JobSource,
    emit: &mut impl FnMut(JobEvent),
) -> Result<PreparedInput, String> {
    match source {
        JobSource::Local(input) => Ok(PreparedInput {
            output: unique_output_path(default_output(input)),
            input: input.clone(),
            temporary_directory: None,
        }),
        JobSource::Url(url) => download_source(url, emit),
    }
}

fn download_source(url: &str, emit: &mut impl FnMut(JobEvent)) -> Result<PreparedInput, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Enter a complete http:// or https:// media URL".to_owned());
    }

    emit(JobEvent::Stage(Stage::DownloadingSource));
    emit(JobEvent::Log(
        "Resolving one public URL (playlists and live streams are disabled)".to_owned(),
    ));

    let temporary_directory = std::env::temp_dir().join(session_name());
    fs::create_dir_all(&temporary_directory)
        .map_err(|error| format!("Could not create the download directory: {error}"))?;
    let template = temporary_directory.join("%(title).180B-%(id)s.%(ext)s");
    let template = path_text(&template)?;

    let mut command = tools::command("yt-dlp", YT_DLP_ENV)?;
    command.args([
        "--ignore-config",
        "--no-playlist",
        "--no-warnings",
        "--no-progress",
        "--no-live-from-start",
        "--match-filter",
        "duration <=? 21600 & !is_live",
        "--max-filesize",
        "2G",
    ]);
    if let Some(deno) = tools::resolve("deno", DENO_ENV) {
        command
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    let output = command
        .args([
            "--format",
            "bestaudio/best",
            "--output",
            template,
            "--print",
            "after_move:filepath",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Could not start yt-dlp: {error}"))?;

    if !output.status.success() {
        let _ = fs::remove_dir_all(&temporary_directory);
        return Err(command_failure("yt-dlp", &output));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let input = stdout
        .lines()
        .rev()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| "yt-dlp finished without producing a media file".to_owned())?;
    let output = match output_for_download(&input) {
        Ok(output) => output,
        Err(error) => {
            let _ = fs::remove_dir_all(&temporary_directory);
            return Err(error);
        }
    };
    emit(JobEvent::Log(format!(
        "Source downloaded: {}",
        input.file_name().unwrap_or_default().to_string_lossy()
    )));

    Ok(PreparedInput {
        input,
        output,
        temporary_directory: Some(temporary_directory),
    })
}

fn run_pipeline(
    request: &PreparedInput,
    model: &str,
    session: &str,
    remote_input: &str,
    remote_output: &str,
    emit: &mut impl FnMut(JobEvent),
) -> Result<(), String> {
    emit(JobEvent::Stage(Stage::Allocating));
    let output = colab(&["new", "-s", session, "--gpu", "T4"], None)?;
    emit(JobEvent::Log(short_output("T4 runtime ready", &output)));

    emit(JobEvent::Stage(Stage::Uploading));
    let input = path_text(&request.input)?;
    let output = colab(&["upload", "-s", session, input, remote_input], None)?;
    emit(JobEvent::Log(short_output("Media uploaded", &output)));

    if let Ok(media_seconds) = probe_duration(session, remote_input) {
        let factor = if model.contains("turbo") { 0.05 } else { 0.33 };
        let processing_seconds = media_seconds * factor;
        emit(JobEvent::Estimate(TimeEstimate {
            media_seconds,
            processing_seconds,
        }));
        emit(JobEvent::Log(format!(
            "Estimated transcription time: ~{} for {} of media",
            format_time(processing_seconds),
            format_time(media_seconds)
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

fn transcription_script(input: &str, output: &str, model: &str) -> String {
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
print("SONDA_DURATION=" + str(float(json.loads(result.stdout)["format"]["duration"])))
"#
    );
    let output = colab(&["exec", "-s", session, "--timeout", "60"], Some(&script))?;
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("SONDA_DURATION="))
        .ok_or_else(|| "ffprobe did not return a media duration".to_owned())?
        .parse::<f64>()
        .map_err(|error| format!("Could not parse the media duration: {error}"))
}

fn session_name() -> String {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    format!("sonda-{timestamp}-{}", std::process::id())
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

pub fn format_time(seconds: f64) -> String {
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

fn output_for_download(input: &Path) -> Result<PathBuf, String> {
    let directory = std::env::var_os("HOME").map_or_else(
        || std::env::current_dir().map_err(|error| error.to_string()),
        |home| Ok(PathBuf::from(home).join("Downloads")),
    )?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    let stem = input
        .file_stem()
        .unwrap_or_else(|| OsStr::new("transcript"))
        .to_string_lossy();
    Ok(unique_output_path(
        directory.join(stem.as_ref()).with_extension("txt"),
    ))
}

pub fn default_output(input: &Path) -> PathBuf {
    let mut path = input.to_path_buf();
    path.set_extension("txt");
    path
}

fn unique_output_path(path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }

    let directory = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .unwrap_or_else(|| OsStr::new("transcript"))
        .to_string_lossy();
    let extension = path
        .extension()
        .unwrap_or_else(|| OsStr::new("txt"))
        .to_string_lossy();

    for index in 2.. {
        let candidate = directory.join(format!("{stem}-{index}.{extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }

    unreachable!("the collision-safe filename index range was exhausted")
}

#[cfg(test)]
mod tests {
    use super::unique_output_path;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn appends_the_first_available_number_to_colliding_paths() {
        let directory = std::env::temp_dir().join(format!(
            "sonda-collision-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after the Unix epoch")
                .as_nanos()
        ));
        fs::create_dir_all(&directory).expect("test directory should be created");

        let original = directory.join("meeting.txt");
        fs::write(&original, "existing").expect("original file should be created");
        fs::write(directory.join("meeting-2.txt"), "existing")
            .expect("first suffix should be created");

        let available = unique_output_path(original);

        assert_eq!(available, directory.join("meeting-3.txt"));
        fs::remove_dir_all(directory).expect("test directory should be removed");
    }
}
