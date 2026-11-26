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
        // A playlist link must be expanded with `resolve_link` first; never
        // download more than one of its videos here.
        "--playlist-items",
        "1",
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
        .ok_or_else(|| skipped_download(&output))?;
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

/// Explain why yt-dlp exited successfully without a file.
fn skipped_download(output: &std::process::Output) -> String {
    let text = [&output.stdout, &output.stderr]
        .map(|stream| String::from_utf8_lossy(stream).to_ascii_lowercase())
        .join("\n");
    if text.contains("does not pass filter") {
        "yt-dlp skipped this media: live streams and media longer than six hours are not supported"
            .to_owned()
    } else if text.contains("max-filesize") {
        "yt-dlp skipped this media because it is larger than 2 GiB".to_owned()
    } else {
        "yt-dlp finished without producing a media file".to_owned()
    }
}

/// The most videos one playlist link adds.
pub const PLAYLIST_LIMIT: usize = 200;

/// One media item a link refers to.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkEntry {
    pub url: String,
    pub title: Option<String>,
    pub duration: Option<f64>,
}

/// The media items behind one link.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedLink {
    pub entries: Vec<LinkEntry>,
    /// Set when the link was a playlist.
    pub playlist: Option<PlaylistInfo>,
    /// The link is one video that also names a playlist, which
    /// `resolve_link(url, true, ..)` would add instead.
    pub belongs_to_playlist: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistInfo {
    pub title: Option<String>,
    /// Videos in the playlist, including any beyond [`PLAYLIST_LIMIT`].
    pub total: usize,
}

/// List the media a public link refers to without downloading it. A playlist
/// link expands to its first [`PLAYLIST_LIMIT`] videos. A link to a video in a
/// playlist stays one video unless `whole_playlist` is set.
pub fn resolve_link(
    url: &str,
    whole_playlist: bool,
    cancellation: &Cancellation,
) -> Result<ResolvedLink, String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Enter a complete http:// or https:// media URL".to_owned());
    }
    let mut command = tools::command("yt-dlp", YT_DLP_ENV)?;
    command.args([
        "--ignore-config",
        "--flat-playlist",
        "--skip-download",
        "--no-warnings",
        if whole_playlist {
            "--yes-playlist"
        } else {
            "--no-playlist"
        },
        "--playlist-end",
        &PLAYLIST_LIMIT.to_string(),
    ]);
    if let Some(deno) = tools::resolve("deno", DENO_ENV) {
        command
            .arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    command.args([
        "--print",
        "%(.{title,duration,webpage_url,url,playlist_title,playlist_count})j",
        "--",
        url,
    ]);
    let output = process::run_keeping(
        &mut command,
        None,
        cancellation,
        Duration::from_mins(2),
        8 * 1024 * 1024,
    )
    .map_err(|error| format!("yt-dlp: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr
            .lines()
            .rev()
            .find_map(|line| line.trim().strip_prefix("ERROR:"))
            .map_or_else(
                || command_failure("yt-dlp", &output),
                |line| line.trim().to_owned(),
            ));
    }
    parse_resolution(url, &String::from_utf8_lossy(&output.stdout))
}

fn parse_resolution(url: &str, stdout: &str) -> Result<ResolvedLink, String> {
    let mut entries = Vec::new();
    let mut playlist = None;
    for line in stdout.lines().filter(|line| line.starts_with('{')) {
        let value: serde_json::Value = serde_json::from_str(line)
            .map_err(|error| format!("yt-dlp returned unreadable metadata: {error}"))?;
        let text = |key: &str| {
            value
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let Some(entry_url) = text("webpage_url")
            .or_else(|| text("url"))
            .filter(|link| link.starts_with("https://") || link.starts_with("http://"))
        else {
            continue;
        };
        if value.get("playlist_count").is_some() || text("playlist_title").is_some() {
            playlist.get_or_insert_with(|| PlaylistInfo {
                title: text("playlist_title"),
                total: value
                    .get("playlist_count")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|count| usize::try_from(count).ok())
                    .unwrap_or(0),
            });
        }
        entries.push(LinkEntry {
            url: entry_url,
            title: text("title"),
            duration: value
                .get("duration")
                .and_then(serde_json::Value::as_f64)
                .filter(|seconds| seconds.is_finite() && *seconds > 0.0),
        });
    }
    if entries.is_empty() {
        return Err("No downloadable media was found at this link".to_owned());
    }
    if let Some(playlist) = &mut playlist {
        playlist.total = playlist.total.max(entries.len());
    }
    let belongs_to_playlist = playlist.is_none() && names_a_playlist(url);
    Ok(ResolvedLink {
        entries,
        playlist,
        belongs_to_playlist,
    })
}

/// Whether a link carries a `list=` playlist parameter.
fn names_a_playlist(url: &str) -> bool {
    url.split_once('?').is_some_and(|(_, query)| {
        query
            .split(['&', '#'])
            .any(|pair| pair.strip_prefix("list=").is_some_and(|id| !id.is_empty()))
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

/// The person's downloads folder. On Linux and the BSDs this honors
/// `XDG_DOWNLOAD_DIR` from the environment or `user-dirs.dirs`, so a
/// Spanish desktop's `~/Descargas` is used instead of creating `~/Downloads`.
fn downloads_folder(home: &Path) -> PathBuf {
    let fallback = home.join("Downloads");
    if cfg!(any(windows, target_os = "macos")) {
        return fallback;
    }
    let configured = std::env::var("XDG_DOWNLOAD_DIR").ok().or_else(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map_or_else(|| home.join(".config"), PathBuf::from);
        fs::read_to_string(config.join("user-dirs.dirs"))
            .ok()
            .and_then(|dirs| user_dirs_download(&dirs))
    });
    configured
        .map(|folder| PathBuf::from(folder.replace("$HOME", &home.to_string_lossy())))
        .filter(|folder| folder.is_absolute() && folder != home)
        .unwrap_or(fallback)
}

/// `XDG_DOWNLOAD_DIR="$HOME/Descargas"` from a `user-dirs.dirs` file.
fn user_dirs_download(dirs: &str) -> Option<String> {
    dirs.lines().find_map(|line| {
        let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?;
        Some(value.trim_matches('"').to_owned())
    })
}

fn output_for_download(input: &Path) -> Result<PathBuf, String> {
    let directory = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(
            || std::env::current_dir().map_err(|error| error.to_string()),
            |home| Ok(downloads_folder(Path::new(&home))),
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

    #[test]
    fn link_transcripts_go_to_the_configured_downloads_folder() {
        let dirs = "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Escritorio\"\nXDG_DOWNLOAD_DIR=\"$HOME/Descargas\"\n";
        assert_eq!(user_dirs_download(dirs).as_deref(), Some("$HOME/Descargas"));
        assert_eq!(user_dirs_download("XDG_MUSIC_DIR=\"$HOME/Música\""), None);
    }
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
    fn a_playlist_expands_into_its_videos() {
        let stdout = concat!(
            r#"{"title": "One", "duration": 61, "webpage_url": "https://www.youtube.com/watch?v=a", "url": "https://www.youtube.com/watch?v=a", "playlist_title": "Talks", "playlist_count": 11}"#,
            "\n",
            r#"{"webpage_url": "https://www.youtube.com/watch?v=b", "url": "https://www.youtube.com/watch?v=b", "playlist_title": "Talks", "playlist_count": 11}"#,
            "\n",
        );
        let link = parse_resolution("https://www.youtube.com/playlist?list=PL1", stdout).unwrap();
        assert_eq!(
            link.playlist,
            Some(PlaylistInfo {
                title: Some("Talks".to_owned()),
                total: 11
            })
        );
        assert!(!link.belongs_to_playlist);
        assert_eq!(link.entries.len(), 2);
        assert_eq!(link.entries[0].title.as_deref(), Some("One"));
        assert_eq!(link.entries[0].duration, Some(61.0));
        assert_eq!(link.entries[1].url, "https://www.youtube.com/watch?v=b");
        assert_eq!(link.entries[1].title, None);
    }

    #[test]
    fn a_video_in_a_playlist_stays_one_video() {
        let stdout = r#"{"title": "Talk", "duration": 4342, "webpage_url": "https://www.youtube.com/watch?v=a"}"#;
        let link =
            parse_resolution("https://www.youtube.com/watch?v=a&list=PL1&index=2", stdout).unwrap();
        assert_eq!(link.playlist, None);
        assert!(link.belongs_to_playlist);
        assert_eq!(link.entries.len(), 1);
        assert!(!names_a_playlist(
            "https://example.com/watch?v=a&playlist=1"
        ));
        assert!(parse_resolution("https://example.com", "").is_err());
    }

    #[test]
    fn output_names_preserve_dots_in_the_title() {
        let input = Path::new("charla.v2-123.mp3");
        assert_eq!(default_output(input), PathBuf::from("charla.v2-123.txt"));
        assert_eq!(download_name(input), "charla.v2-123.txt");
    }
}
