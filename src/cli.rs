//! Command-line interface for scripts and AI agents. Without a command, the
//! binary opens the desktop app.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};

use crate::i18n::{self, Language};
use crate::job::{
    self, Cancellation, JobEvent, JobRequest, JobSource, PLAYLIST_LIMIT, QueueEvent, QueueItem,
    QueueRequest, Sidecar, Stage, TranscriptionLanguage, WhisperModel,
};

const SKILL: &str = include_str!("../skills/pudu-transcript/SKILL.md");

const FAILED: u8 = 1;
const INVALID_INPUT: u8 = 2;
const SETUP_INCOMPLETE: u8 = 3;
const CANCELLED: u8 = 130;

const EXIT_CODES: &str = "\
Exit codes:
  0    Success
  1    The transcription job failed
  2    Invalid arguments or source
  3    Setup incomplete: a required sidecar or Colab authentication is missing
  130  Cancelled by SIGINT or SIGTERM";

#[derive(Parser)]
#[command(
    name = "pudu-transcript",
    version,
    about = "Transcribe audio or video into a .txt file with Whisper on a disposable Google Colab GPU",
    after_help = "Run without a command to open the desktop app. AI agents: run `pudu-transcript --skill`.",
    after_long_help = after_long_help(),
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Print the agent skill (SKILL.md) describing how to drive this CLI, then exit
    #[arg(long, conflicts_with = "files")]
    skill: bool,

    /// Media files to add to the desktop app's queue
    #[arg(value_name = "FILE")]
    files: Vec<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

fn after_long_help() -> String {
    format!(
        "\
Run without a command to open the desktop app.

Examples:
  pudu-transcript doctor
  pudu-transcript transcribe ~/audio/entrevista.mp3
  pudu-transcript transcribe --language en ~/audio/lecture.m4a
  pudu-transcript transcribe --language auto --model accurate --json 'https://www.youtube.com/watch?v=…'
  pudu-transcript transcribe --playlist 'https://www.youtube.com/playlist?list=…'
  pudu-transcript transcribe ~/audio/*.m4a

{EXIT_CODES}

Media is uploaded to a temporary Google Colab session. Only submit media you are
allowed to process and download.

AI agents: `pudu-transcript --skill` prints a SKILL.md with the full workflow."
    )
}

#[derive(Subcommand)]
enum Command {
    /// Transcribe local media files or public URLs into .txt transcripts
    #[command(long_about = TRANSCRIBE_ABOUT, after_long_help = EXIT_CODES)]
    Transcribe(TranscribeArgs),
    /// Check the sidecars and Colab authentication needed to transcribe
    #[command(long_about = DOCTOR_ABOUT, after_long_help = DOCTOR_EXIT_CODES)]
    Doctor {
        /// Print one JSON object instead of text
        #[arg(long)]
        json: bool,
    },
    /// List the supported Whisper models
    Models {
        /// Print a JSON array instead of text
        #[arg(long)]
        json: bool,
    },
    /// List the values accepted by `transcribe --language`
    Languages {
        /// Print a JSON array instead of text
        #[arg(long)]
        json: bool,
    },
}

const DOCTOR_ABOUT: &str = "\
Check the sidecars and Colab authentication needed to transcribe.

The authentication check never prompts. When credentials are missing, doctor
prints the command a person must run once in a terminal to sign in.";

const DOCTOR_EXIT_CODES: &str = "\
Exit codes:
  0  Local files can be transcribed
  3  Setup incomplete: a required sidecar or Colab authentication is missing";

const TRANSCRIBE_ABOUT: &str = "\
Transcribe local media files or public URLs into .txt transcripts.

Whisper transcribes in the language given by --language, Spanish by default. It
does not translate: speech in another language comes out garbled. Pass the
language spoken in the recording, or `auto` to detect it from the first 30
seconds; detection applies one language to the whole file. The job logs the
language Whisper used.

The job allocates a Colab T4 runtime, uploads the media, installs Whisper,
transcribes, downloads the transcript, and releases the runtime. Expect several
minutes even for short media.

Several sources share one runtime: it is allocated and Whisper is installed
once, then each source is transcribed in order. The next URL downloads while the
current source transcribes. A source that fails does not stop the others. A
playlist link needs --playlist, which adds each of its videos, up to 200.

The transcript is written beside a local source (same name, .txt) or into
~/Downloads for a URL. Existing files are never overwritten: a -2, -3, ... suffix
is added instead.

Progress goes to stderr and stdout receives only the transcript path. With
--json, stdout receives one JSON event per line, ending with
{\"event\":\"finished\",\"status\":\"complete\"|\"failed\"|\"cancelled\",...}.

With several sources, stdout receives each transcript path as it is saved. With
--json, the first event is {\"event\":\"queue\",\"sources\":[...]}, each source's
events carry its zero-based \"item\" index and end with its own \"finished\"
event, and the last line is {\"event\":\"queue_finished\",...} with the counts.
The exit code is 0 only when every source completed.

SIGINT or SIGTERM cancels the job and releases the runtime. A second signal
exits immediately without cleanup.";

#[derive(Args)]
struct TranscribeArgs {
    /// Local audio or video files, or public http:// or https:// URLs
    #[arg(required = true, value_name = "SOURCE")]
    sources: Vec<String>,

    /// Transcribe each video of a playlist link, up to 200 per link. A link to
    /// a video in a playlist then adds the whole playlist
    #[arg(long)]
    playlist: bool,

    /// Language spoken in the recording: a Whisper language code, or `auto`
    /// to detect it. See `pudu-transcript languages`
    #[arg(
        short,
        long,
        value_name = "CODE",
        default_value = "es",
        value_parser = parse_language
    )]
    language: TranscriptionLanguage,

    /// Transcription quality
    #[arg(short, long, value_enum, default_value_t = ModelChoice::Faster)]
    model: ModelChoice,

    /// Print one JSON event per line on stdout, with no progress text on stderr
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ModelChoice {
    /// Whisper large-v3-turbo, the quickest
    #[value(alias = "large-v3-turbo")]
    Faster,
    /// Whisper large-v3, slower and more accurate
    #[value(alias = "large-v3")]
    Accurate,
}

impl ModelChoice {
    const fn model(self) -> WhisperModel {
        match self {
            Self::Faster => WhisperModel::LargeV3Turbo,
            Self::Accurate => WhisperModel::LargeV3,
        }
    }

    fn name(self) -> String {
        self.to_possible_value()
            .map(|value| value.get_name().to_owned())
            .unwrap_or_default()
    }
}

/// What the binary should do for its command-line arguments.
pub enum Invocation {
    /// Open the desktop app with these files queued.
    Desktop(Vec<PathBuf>),
    Exit(ExitCode),
}

pub fn run() -> Invocation {
    // macOS may pass a process serial number to apps opened from Finder.
    let arguments = std::env::args_os().filter(|argument| {
        !argument
            .to_str()
            .is_some_and(|argument| argument.starts_with("-psn_"))
    });
    let cli = Cli::parse_from(arguments);
    if cli.skill {
        print_stdout(SKILL);
        return Invocation::Exit(ExitCode::SUCCESS);
    }
    let code = match cli.command {
        None => match desktop_files(cli.files) {
            Ok(files) => return Invocation::Desktop(files),
            Err(error) => {
                eprintln!("error: {error}\n\nFor more information, try '--help'.");
                ExitCode::from(INVALID_INPUT)
            }
        },
        Some(Command::Transcribe(arguments)) => transcribe(&arguments),
        Some(Command::Doctor { json }) => doctor(json),
        Some(Command::Models { json }) => models(json),
        Some(Command::Languages { json }) => languages(json),
    };
    Invocation::Exit(code)
}

/// Files passed to the desktop app must exist, so a mistyped command is an
/// error rather than a queued file.
fn desktop_files(files: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    files
        .into_iter()
        .map(|file| {
            std::path::absolute(&file)
                .ok()
                .filter(|path| path.exists())
                .ok_or_else(|| {
                    format!(
                        "'{}' is neither a command nor an existing file",
                        file.display()
                    )
                })
        })
        .collect()
}

/// Writes to stdout, ignoring a closed pipe such as `| head`.
fn print_stdout(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}

fn print_json(value: &Value) {
    print_stdout(&format!("{value}\n"));
}

fn transcribe(arguments: &TranscribeArgs) -> ExitCode {
    let mut sources = Vec::new();
    for value in &arguments.sources {
        match parse_source(value) {
            Ok(source) => sources.push(source),
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::from(INVALID_INPUT);
            }
        }
    }
    let mut required = vec![Sidecar::Colab];
    if sources
        .iter()
        .any(|source| matches!(source, JobSource::Url(_)))
    {
        required.push(Sidecar::YtDlp);
    }
    if let Some(missing) = required.into_iter().find(|sidecar| !sidecar.is_available()) {
        eprintln!(
            "error: the `{}` sidecar is not available. Run `pudu-transcript doctor` for details.",
            missing.name()
        );
        return ExitCode::from(SETUP_INCOMPLETE);
    }
    let cancellation = Cancellation::default();
    cancel_on_signal(&cancellation);
    let sources = match expand_links(sources, arguments, &cancellation) {
        Ok(sources) => sources,
        Err((code, error)) => {
            eprintln!("error: {error}");
            return ExitCode::from(code);
        }
    };

    if let [source] = sources.as_slice() {
        let request = JobRequest {
            source: source.clone(),
            model: arguments.model.model(),
            language: arguments.language,
        };
        let mut code = FAILED;
        let json = arguments.json;
        job::run(&request, &cancellation, |event| {
            if let Some(outcome) = report(&event, json) {
                code = outcome;
            }
        });
        return ExitCode::from(code);
    }
    transcribe_queue(sources, arguments, &cancellation)
}

/// Replace each URL with the videos it refers to. A playlist needs
/// `--playlist`, so a link never downloads more than the person asked for.
fn expand_links(
    sources: Vec<JobSource>,
    arguments: &TranscribeArgs,
    cancellation: &Cancellation,
) -> Result<Vec<JobSource>, (u8, String)> {
    let mut expanded = Vec::new();
    for source in sources {
        let JobSource::Url(url) = &source else {
            expanded.push(source);
            continue;
        };
        if !arguments.json {
            eprintln!("Reading {url}");
        }
        let link = job::resolve_link(url, arguments.playlist, cancellation).map_err(|error| {
            if cancellation.is_requested() {
                (CANCELLED, "cancelled".to_owned())
            } else {
                (FAILED, format!("{url}: {error}"))
            }
        })?;
        if let Some(playlist) = &link.playlist {
            if !arguments.playlist {
                return Err((
                    INVALID_INPUT,
                    format!(
                        "{url} is a playlist of {} videos. Pass --playlist to transcribe each of them.",
                        playlist.total
                    ),
                ));
            }
            if playlist.total > link.entries.len() && !arguments.json {
                eprintln!(
                    "warning: only the first {PLAYLIST_LIMIT} of {} videos in {url} are transcribed",
                    playlist.total
                );
            }
        }
        expanded.extend(
            link.entries
                .into_iter()
                .map(|entry| JobSource::Url(entry.url)),
        );
    }
    Ok(expanded)
}

fn source_label(source: &JobSource) -> String {
    match source {
        JobSource::Local(path) => path.display().to_string(),
        JobSource::Url(url) => url.clone(),
    }
}

fn transcribe_queue(
    sources: Vec<JobSource>,
    arguments: &TranscribeArgs,
    cancellation: &Cancellation,
) -> ExitCode {
    let json = arguments.json;
    let total = sources.len();
    if json {
        print_json(&json!({
            "event": "queue",
            "sources": sources.iter().map(source_label).collect::<Vec<_>>(),
        }));
    } else {
        eprintln!("Transcribing {total} sources on one Colab runtime:");
        for (index, source) in sources.iter().enumerate() {
            eprintln!("  {}. {}", index + 1, source_label(source));
        }
    }
    let request = QueueRequest {
        items: sources.into_iter().map(QueueItem::new).collect(),
        model: arguments.model.model(),
        language: arguments.language,
    };
    let mut outcomes = vec![None; total];
    job::run_queue(&request, cancellation, |event| match event {
        QueueEvent::Item(index, event) => {
            if let Some(code) = exit_code(&event) {
                outcomes[index] = Some(code);
            }
            if json {
                if let Some(mut value) = event_json(&event) {
                    value["item"] = json!(index);
                    print_json(&value);
                }
            } else {
                if matches!(
                    event,
                    JobEvent::Stage(
                        Stage::DownloadingSource | Stage::Allocating | Stage::Uploading
                    )
                ) {
                    eprintln!("[{}/{total}]", index + 1);
                }
                print_event(&event);
            }
        }
        QueueEvent::Runtime(event) => {
            if json {
                if let Some(value) = event_json(&event) {
                    print_json(&value);
                }
            } else {
                print_event(&event);
            }
        }
        QueueEvent::Finished => {}
    });
    let count = |wanted: u8| {
        outcomes
            .iter()
            .filter(|code| **code == Some(wanted))
            .count()
    };
    let (complete, cancelled) = (count(0), count(CANCELLED));
    let failed = total - complete - cancelled;
    if json {
        print_json(&json!({
            "event": "queue_finished",
            "complete": complete,
            "failed": failed,
            "cancelled": cancelled,
        }));
    } else {
        eprintln!(
            "{complete} of {total} transcripts saved, {failed} failed, {cancelled} cancelled."
        );
    }
    ExitCode::from(if cancellation.is_requested() {
        CANCELLED
    } else if complete == total {
        0
    } else {
        FAILED
    })
}

fn parse_language(value: &str) -> Result<TranscriptionLanguage, String> {
    TranscriptionLanguage::from_identifier(value).ok_or_else(|| {
        "use `auto` or a Whisper language code such as en, es, or cs. \
         Run `pudu-transcript languages` for the full list"
            .to_owned()
    })
}

fn parse_source(value: &str) -> Result<JobSource, String> {
    if value.starts_with("https://") || value.starts_with("http://") {
        return Ok(JobSource::Url(value.to_owned()));
    }
    if value.contains("://") {
        return Err(format!(
            "unsupported URL: {value}. Use a complete http:// or https:// URL."
        ));
    }
    let path = std::path::absolute(value).map_err(|error| format!("{value}: {error}"))?;
    if !path.is_file() {
        return Err(format!("media file not found: {}", path.display()));
    }
    Ok(JobSource::Local(path))
}

/// The first signal requests cancellation so the job can release the Colab
/// runtime; a second one exits at once.
fn cancel_on_signal(cancellation: &Cancellation) {
    let requested = Arc::new(AtomicBool::new(false));
    for &signal in signal_hook::consts::TERM_SIGNALS {
        // Registered first, so it only fires once the flag below is set.
        let _ = signal_hook::flag::register_conditional_shutdown(
            signal,
            i32::from(CANCELLED),
            Arc::clone(&requested),
        );
        let _ = signal_hook::flag::register(signal, Arc::clone(&requested));
    }
    let cancellation = cancellation.clone();
    thread::spawn(move || {
        while !requested.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(100));
        }
        eprintln!(
            "Cancelling: stopping the job and releasing the Colab runtime. \
             Signal again to exit without cleanup."
        );
        cancellation.cancel();
    });
}

/// Prints one job event and returns the exit code once the job is over.
fn report(event: &JobEvent, json: bool) -> Option<u8> {
    if json {
        if let Some(value) = event_json(event) {
            print_json(&value);
        }
    } else {
        print_event(event);
    }
    exit_code(event)
}

const fn exit_code(event: &JobEvent) -> Option<u8> {
    match event {
        JobEvent::Finished(Ok(_)) => Some(0),
        JobEvent::Finished(Err(_)) => Some(FAILED),
        JobEvent::Cancelled => Some(CANCELLED),
        _ => None,
    }
}

fn event_json(event: &JobEvent) -> Option<Value> {
    Some(match event {
        // The `finished` event carries the terminal status.
        JobEvent::Stage(Stage::Complete | Stage::Failed | Stage::Cancelled) => return None,
        JobEvent::Stage(stage) => json!({
            "event": "stage",
            "stage": stage_identifier(*stage),
            "progress": stage.progress(),
        }),
        JobEvent::Log(message) => json!({ "event": "log", "message": message }),
        JobEvent::CleanupWarning(message) => {
            json!({ "event": "cleanup_warning", "message": message })
        }
        JobEvent::Estimate(estimate) => json!({
            "event": "estimate",
            "media_seconds": estimate.media_seconds,
            "processing_seconds": estimate.processing_seconds,
        }),
        JobEvent::Finished(Ok(path)) => json!({
            "event": "finished",
            "status": "complete",
            "transcript": path.display().to_string(),
        }),
        JobEvent::Finished(Err(error)) => json!({
            "event": "finished",
            "status": "failed",
            "error": error,
        }),
        JobEvent::Cancelled => json!({ "event": "finished", "status": "cancelled" }),
    })
}

fn print_event(event: &JobEvent) {
    match event {
        // The runtime also logs the estimate as a readable line.
        JobEvent::Stage(Stage::Complete | Stage::Failed | Stage::Cancelled)
        | JobEvent::Estimate(_) => {}
        JobEvent::Stage(stage) => {
            eprintln!("[{:>3}%] {}", stage.progress(), stage_label(*stage));
        }
        JobEvent::Log(message) => eprintln!("       {message}"),
        JobEvent::CleanupWarning(message) => eprintln!("warning: {message}"),
        JobEvent::Finished(Ok(path)) => {
            eprintln!("Transcript saved.");
            print_stdout(&format!("{}\n", path.display()));
        }
        JobEvent::Finished(Err(error)) => eprintln!("error: {error}"),
        JobEvent::Cancelled => eprintln!("Transcription cancelled."),
    }
}

const fn stage_identifier(stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => "queued",
        Stage::DownloadingSource => "downloading_source",
        Stage::Allocating => "allocating",
        Stage::Uploading => "uploading",
        Stage::Installing => "installing",
        Stage::Transcribing => "transcribing",
        Stage::Downloading => "downloading",
        Stage::CleaningUp => "cleaning_up",
        Stage::Complete => "complete",
        Stage::Failed => "failed",
        Stage::Cancelled => "cancelled",
    }
}

const fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => "Queued",
        Stage::DownloadingSource => "Downloading the source with yt-dlp",
        Stage::Allocating => "Allocating a Colab T4 runtime",
        Stage::Uploading => "Uploading media",
        Stage::Installing => "Installing Whisper",
        Stage::Transcribing => "Transcribing",
        Stage::Downloading => "Downloading the transcript",
        Stage::CleaningUp => "Releasing the Colab runtime",
        Stage::Complete => "Complete",
        Stage::Failed => "Failed",
        Stage::Cancelled => "Cancelled",
    }
}

struct SidecarReport {
    sidecar: Sidecar,
    available: bool,
    location: Option<PathBuf>,
}

impl SidecarReport {
    const fn needed_for(&self) -> &'static str {
        match self.sidecar {
            Sidecar::Colab => "all sources",
            Sidecar::YtDlp => "URL sources",
            Sidecar::Deno => "optional: helps yt-dlp extract some sites",
        }
    }
}

fn doctor(json: bool) -> ExitCode {
    let reports: Vec<_> = Sidecar::ALL
        .into_iter()
        .map(|sidecar| SidecarReport {
            sidecar,
            available: sidecar.is_available(),
            location: sidecar.location(),
        })
        .collect();
    let available = |wanted: Sidecar| {
        reports
            .iter()
            .any(|report| report.sidecar == wanted && report.available)
    };
    let colab = available(Sidecar::Colab);
    let authentication = colab.then(job::check_colab_authentication);
    let authenticated = matches!(authentication, Some(Ok(())));
    let local_ready = colab && authenticated;
    let url_ready = local_ready && available(Sidecar::YtDlp);
    let sign_in = job::colab_authentication_command();

    if json {
        print_json(&json!({
            "ready": { "local": local_ready, "url": url_ready },
            "colab_authenticated": authenticated,
            "colab_authentication_error": authentication.and_then(Result::err),
            "colab_authentication_command": sign_in,
            "sidecars": reports.iter().map(|report| json!({
                "name": report.sidecar.name(),
                "available": report.available,
                "path": report.location.as_ref().map(|path| path.display().to_string()),
                "needed_for": report.needed_for(),
            })).collect::<Vec<_>>(),
        }));
    } else {
        print_doctor(&reports, authentication.as_ref(), sign_in.as_deref());
        let readiness = |ready| if ready { "ready" } else { "not ready" };
        print_stdout(&format!(
            "\nLocal files: {}\nPublic URLs: {}\n",
            readiness(local_ready),
            readiness(url_ready)
        ));
    }
    ExitCode::from(if local_ready { 0 } else { SETUP_INCOMPLETE })
}

fn print_doctor(
    reports: &[SidecarReport],
    authentication: Option<&Result<(), String>>,
    sign_in: Option<&str>,
) {
    let mut text = String::from("Sidecars:\n");
    for report in reports {
        let location = match (&report.location, report.available) {
            (Some(path), _) => path.display().to_string(),
            (None, true) => "inside WSL".to_owned(),
            (None, false) => "not found".to_owned(),
        };
        let _ = writeln!(
            text,
            "  {:<7} {:<8} {location}  ({})",
            report.sidecar.name(),
            if report.available { "ok" } else { "missing" },
            report.needed_for(),
        );
    }
    text.push_str("\nColab authentication: ");
    match authentication {
        None => text.push_str("not checked, colab is missing\n"),
        Some(Ok(())) => text.push_str("ok\n"),
        Some(Err(error)) => {
            let detail = error
                .lines()
                .rev()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("unknown error");
            let _ = writeln!(
                text,
                "required ({detail})\n  A person must run this once in a terminal and follow its prompt:\n    {}",
                sign_in.unwrap_or("colab whoami")
            );
        }
    }
    print_stdout(&text);
}

fn models(json: bool) -> ExitCode {
    let rows = ModelChoice::value_variants().iter().map(|choice| {
        let model = choice.model();
        (
            choice.name(),
            model.identifier(),
            *choice == ModelChoice::Faster,
            model.processing_factor(),
        )
    });
    if json {
        print_json(&Value::Array(
            rows.map(|(name, identifier, default, factor)| {
                json!({
                    "name": name,
                    "whisper_model": identifier,
                    "default": default,
                    "processing_seconds_per_media_second": factor,
                })
            })
            .collect(),
        ));
    } else {
        let mut text = String::new();
        for (name, identifier, default, factor) in rows {
            let _ = writeln!(
                text,
                "{name:<9} {identifier:<15} ~{factor} s of processing per second of media{}",
                if default { " (default)" } else { "" }
            );
        }
        print_stdout(&text);
    }
    ExitCode::SUCCESS
}

fn languages(json: bool) -> ExitCode {
    let rows = std::iter::once((
        TranscriptionLanguage::DETECT.identifier(),
        i18n::text(Language::English, "detect-language"),
    ))
    .chain(TranscriptionLanguage::spoken().map(|language| {
        (
            language.identifier(),
            i18n::language_name(Language::English, language.identifier()),
        )
    }));
    let default = TranscriptionLanguage::SPANISH.identifier();
    if json {
        print_json(&Value::Array(
            rows.map(|(value, name)| {
                json!({ "value": value, "name": name, "default": value == default })
            })
            .collect(),
        ));
    } else {
        let mut text = String::new();
        for (value, name) in rows {
            let marker = if value == default { " (default)" } else { "" };
            let _ = writeln!(text, "{value:<5} {name}{marker}");
        }
        print_stdout(&text);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    #[test]
    fn command_line_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_command_opens_the_desktop_app() {
        let cli = Cli::try_parse_from(["pudu-transcript"]).unwrap();
        assert!(cli.command.is_none() && !cli.skill && cli.files.is_empty());

        let file = tempfile::NamedTempFile::new().unwrap();
        let cli =
            Cli::try_parse_from(["pudu-transcript".as_ref(), file.path().as_os_str()]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(desktop_files(cli.files).unwrap(), [file.path()]);
        let typo = Cli::try_parse_from(["pudu-transcript", "transcibe"]).unwrap();
        assert!(desktop_files(typo.files).is_err());
        assert!(Cli::try_parse_from(["pudu-transcript", "--skill", "a.mp3"]).is_err());
    }

    #[test]
    fn skill_flag_stands_alone() {
        assert!(Cli::try_parse_from(["pudu-transcript", "--skill"]).is_ok());
        assert!(Cli::try_parse_from(["pudu-transcript", "--skill", "models"]).is_err());
    }

    #[test]
    fn transcribe_takes_several_sources_and_a_playlist_flag() {
        let cli = Cli::try_parse_from([
            "pudu-transcript",
            "transcribe",
            "--playlist",
            "a.mp3",
            "https://example.test/list",
        ])
        .unwrap();
        let Some(Command::Transcribe(arguments)) = cli.command else {
            panic!("expected transcribe");
        };
        assert!(arguments.playlist);
        assert_eq!(arguments.sources, ["a.mp3", "https://example.test/list"]);
        assert!(Cli::try_parse_from(["pudu-transcript", "transcribe"]).is_err());
    }

    #[test]
    fn whisper_identifiers_are_accepted_as_model_aliases() {
        let cli = Cli::try_parse_from(["pudu-transcript", "transcribe", "-m", "large-v3", "a.mp3"])
            .unwrap();
        let Some(Command::Transcribe(arguments)) = cli.command else {
            panic!("expected transcribe");
        };
        assert!(arguments.model == ModelChoice::Accurate);
    }

    #[test]
    fn language_defaults_to_spanish_and_accepts_whisper_codes() {
        let language = |arguments: &[&str]| {
            let mut words = vec!["pudu-transcript", "transcribe"];
            words.extend_from_slice(arguments);
            words.push("a.mp3");
            match Cli::try_parse_from(words).map(|cli| cli.command) {
                Ok(Some(Command::Transcribe(arguments))) => Some(arguments.language),
                _ => None,
            }
        };
        assert_eq!(language(&[]), Some(TranscriptionLanguage::SPANISH));
        assert_eq!(
            language(&["--language", "auto"]),
            Some(TranscriptionLanguage::DETECT)
        );
        assert_eq!(
            language(&["-l", "CS"]).map(TranscriptionLanguage::identifier),
            Some("cs")
        );
        assert_eq!(language(&["--language", "klingon"]), None);
    }

    #[test]
    fn sources_are_urls_or_existing_files() {
        assert!(matches!(
            parse_source("https://example.test/video"),
            Ok(JobSource::Url(_))
        ));
        assert!(parse_source("ftp://example.test/video").is_err());
        assert!(parse_source("definitely-missing-media.mp3").is_err());

        let file = tempfile::NamedTempFile::new().unwrap();
        let Ok(JobSource::Local(path)) = parse_source(file.path().to_str().unwrap()) else {
            panic!("expected a local source");
        };
        assert!(path.is_absolute());
    }

    #[test]
    fn json_events_name_stages_and_finish_with_a_status() {
        let stage = event_json(&JobEvent::Stage(Stage::Allocating)).unwrap();
        assert_eq!(stage["stage"], "allocating");
        assert_eq!(stage["progress"], 20);
        assert!(event_json(&JobEvent::Stage(Stage::Complete)).is_none());

        let finished = event_json(&JobEvent::Finished(Ok(PathBuf::from("/tmp/a.txt")))).unwrap();
        assert_eq!(finished["status"], "complete");
        assert_eq!(finished["transcript"], "/tmp/a.txt");
        assert_eq!(
            event_json(&JobEvent::Cancelled).unwrap()["status"],
            "cancelled"
        );
    }

    #[test]
    fn terminal_events_set_the_exit_code() {
        assert_eq!(exit_code(&JobEvent::Finished(Ok(PathBuf::new()))), Some(0));
        assert_eq!(
            exit_code(&JobEvent::Finished(Err(String::new()))),
            Some(FAILED)
        );
        assert_eq!(exit_code(&JobEvent::Cancelled), Some(CANCELLED));
        assert_eq!(exit_code(&JobEvent::Log(String::new())), None);
    }
}
