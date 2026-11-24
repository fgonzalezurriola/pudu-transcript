use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Cancellation, process, tools};
use super::{JobEvent, SourceAdapter, Stage};

pub(super) const YT_DLP_ENV: &str = "PUDU_TRANSCRIPT_YT_DLP_PATH";
pub(super) const DENO_ENV: &str = "PUDU_TRANSCRIPT_DENO_PATH";

#[derive(Clone, Debug)]
pub enum JobSource {
    Local(PathBuf),
    Url(String),
}

#[derive(Debug, PartialEq, Eq)]
enum PreparationEvent {
    Downloading,
    Log(String),
}

pub(super) struct PreparedInput {
    pub(super) input: PathBuf,
    pub(super) output: PathBuf,
    temporary_directory: Option<TemporaryDirectory>,
}

impl PreparedInput {
    #[cfg(test)]
    pub(super) fn for_test(output: PathBuf) -> Self {
        Self {
            input: PathBuf::from("input.mp3"),
            output,
            temporary_directory: None,
        }
    }

    pub(super) fn cleanup(&mut self) -> Result<(), String> {
        let Some(directory) = &mut self.temporary_directory else {
            return Ok(());
        };
        let path = directory.path().display().to_string();
        directory
            .cleanup()
            .map_err(|error| format!("Temporary-file cleanup warning for {path}: {error}"))
    }
}

pub(super) struct SystemSource;

impl SourceAdapter for SystemSource {
    fn prepare(
        &self,
        source: &JobSource,
        cancellation: &Cancellation,
        emit: &mut dyn FnMut(JobEvent),
    ) -> Result<PreparedInput, String> {
        prepare(source, cancellation, |event| match event {
            PreparationEvent::Downloading => emit(JobEvent::Stage(Stage::DownloadingSource)),
            PreparationEvent::Log(line) => emit(JobEvent::Log(line)),
        })
    }
}

struct TemporaryDirectory {
    path: PathBuf,
    cleaned: bool,
}

impl TemporaryDirectory {
    fn create() -> Result<Self, String> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "pudu-transcript-download-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir_all(&path)
            .map_err(|error| format!("Could not create the download directory: {error}"))?;
        Ok(Self {
            path,
            cleaned: false,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn cleanup(&mut self) -> std::io::Result<()> {
        if self.cleaned {
            return Ok(());
        }
        fs::remove_dir_all(&self.path)?;
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}

pub(super) fn yt_dlp_is_available() -> bool {
    tools::is_available("yt-dlp", YT_DLP_ENV, "--version")
}

pub(super) fn deno_is_available() -> bool {
    tools::is_available("deno", DENO_ENV, "--version")
}

fn prepare(
    source: &JobSource,
    cancellation: &Cancellation,
    mut emit: impl FnMut(PreparationEvent),
) -> Result<PreparedInput, String> {
    cancellation.check()?;
    match source {
        JobSource::Local(input) => prepare_local(input),
        JobSource::Url(url) => download_source(url, cancellation, &mut emit),
    }
}

fn prepare_local(input: &Path) -> Result<PreparedInput, String> {
    if !input.is_file() {
        return Err(format!(
            "The selected media file does not exist: {}",
            input.display()
        ));
    }
    Ok(PreparedInput {
        output: default_output(input),
        input: input.to_path_buf(),
        temporary_directory: None,
    })
}

fn download_source(
    url: &str,
    cancellation: &Cancellation,
    emit: &mut impl FnMut(PreparationEvent),
) -> Result<PreparedInput, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Enter a complete http:// or https:// media URL".to_owned());
    }

    emit(PreparationEvent::Downloading);
    emit(PreparationEvent::Log(
        "Resolving one public URL (playlists and live streams are disabled)".to_owned(),
    ));

    let temporary_directory = TemporaryDirectory::create()?;
    let template = temporary_directory
        .path()
        .join("%(title).180B-%(id)s.%(ext)s");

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
    command
        .args(["--format", "bestaudio/best", "--output"])
        .arg(&template)
        .args(["--print", "after_move:filepath", "--", url]);
    let output = process::run(&mut command, None, cancellation, Duration::from_hours(2))
        .map_err(|error| format!("yt-dlp: {error}"))?;

    if !output.status.success() {
        return Err(command_failure("yt-dlp", &output));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let input = stdout
        .lines()
        .rev()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| "yt-dlp finished without producing a media file".to_owned())?;
    let output = output_for_download(&input)?;
    emit(PreparationEvent::Log(format!(
        "Source downloaded: {}",
        input.file_name().unwrap_or_default().to_string_lossy()
    )));

    Ok(PreparedInput {
        input,
        output,
        temporary_directory: Some(temporary_directory),
    })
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

fn output_for_download(input: &Path) -> Result<PathBuf, String> {
    let directory = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(
            || std::env::current_dir().map_err(|error| error.to_string()),
            |home| Ok(PathBuf::from(home).join("Downloads")),
        )?;
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    Ok(directory.join(download_name(input)))
}

fn download_name(input: &Path) -> String {
    let stem = input
        .file_stem()
        .unwrap_or_else(|| OsStr::new("transcript"))
        .to_string_lossy();
    format!("{stem}.txt")
}

fn default_output(input: &Path) -> PathBuf {
    let mut path = input.to_path_buf();
    path.set_extension("txt");
    path
}

/// Publish only after the download has completed, without overwriting a file
/// created during transcription. The staging file lives on the same volume.
pub(super) fn publish(
    mut staged: tempfile::NamedTempFile,
    requested: &Path,
) -> Result<PathBuf, String> {
    let directory = requested.parent().unwrap_or_else(|| Path::new("."));
    let stem = requested
        .file_stem()
        .unwrap_or_else(|| OsStr::new("transcript"))
        .to_string_lossy();
    for index in 1.. {
        let candidate = if index == 1 {
            requested.to_path_buf()
        } else {
            directory.join(format!("{stem}-{index}.txt"))
        };
        match staged.persist_noclobber(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                staged = error.file;
            }
            Err(error) => {
                return Err(format!(
                    "Could not save {}: {}",
                    candidate.display(),
                    error.error
                ));
            }
        }
    }
    unreachable!("the filename suffix range was exhausted")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn publication_preserves_a_file_created_while_transcribing() {
        let directory = tempfile::tempdir().unwrap();
        let requested = directory.path().join("charla.v2-123.txt");
        let mut staged = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        staged.write_all(b"new transcript").unwrap();
        fs::write(&requested, "created during transcription").unwrap();
        let output = publish(staged, &requested).unwrap();
        assert_eq!(output.file_name().unwrap(), "charla.v2-123-2.txt");
        assert_eq!(
            fs::read_to_string(requested).unwrap(),
            "created during transcription"
        );
        assert_eq!(fs::read_to_string(output).unwrap(), "new transcript");
    }

    #[test]
    fn output_names_preserve_dots_in_the_title() {
        let input = Path::new("charla.v2-123.mp3");
        assert_eq!(default_output(input), PathBuf::from("charla.v2-123.txt"));
        assert_eq!(download_name(input), "charla.v2-123.txt");
    }
}
