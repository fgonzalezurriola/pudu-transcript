use std::path::PathBuf;

use crate::i18n::{self, Language, text};
use crate::job::{self, JobEvent, Stage, TimeEstimate, TranscriptionLanguage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    Local,
    Url,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JobStatus {
    pub stage: Stage,
    pub running: bool,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub estimate: Option<TimeEstimate>,
    pub transcript: Option<PathBuf>,
    pub open_error: Option<String>,
    pub cleanup_warning: Option<String>,
    pub cancelling: bool,
}

impl JobStatus {
    pub fn ready(language: Language) -> Self {
        Self {
            stage: Stage::Queued,
            running: false,
            logs: vec![text(language, "ready-for-source").to_owned()],
            error: None,
            estimate: None,
            transcript: None,
            open_error: None,
            cleanup_warning: None,
            cancelling: false,
        }
    }

    pub fn begin(&mut self, language: Language) {
        self.stage = Stage::Queued;
        self.running = true;
        self.logs = vec![text(language, "job-accepted").to_owned()];
        self.estimate = None;
        self.error = None;
        self.transcript = None;
        self.open_error = None;
        self.cleanup_warning = None;
        self.cancelling = false;
    }

    pub fn apply(&mut self, event: JobEvent, language: Language) {
        match event {
            JobEvent::Stage(next) => self.stage = next,
            JobEvent::Log(line) => self.logs.push(line),
            JobEvent::CleanupWarning(warning) => {
                self.logs.push(warning.clone());
                self.cleanup_warning = Some(warning);
            }
            JobEvent::Cancelled => {
                self.stage = Stage::Cancelled;
                self.running = false;
                self.cancelling = false;
            }
            JobEvent::Estimate(value) => self.estimate = Some(value),
            JobEvent::Finished(outcome) => {
                self.running = false;
                self.cancelling = false;
                match outcome {
                    Ok(path) => {
                        self.stage = Stage::Complete;
                        self.logs.push(format!(
                            "{} {}",
                            text(language, "saved-to"),
                            path.display()
                        ));
                        self.transcript = Some(path);
                    }
                    Err(error) => {
                        self.stage = Stage::Failed;
                        self.error = Some(error.clone());
                        self.logs.push(error);
                    }
                }
            }
        }
    }
}

const MEDIA_FILTER: [&str; 11] = [
    "mp3", "wav", "m4a", "aac", "ogg", "flac", "opus", "mp4", "mkv", "mov", "webm",
];

pub fn pick_media() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Media", &MEDIA_FILTER)
        .pick_file()
}

/// Choose any number of media files. An "All files" filter keeps other
/// formats that ffmpeg can read within reach.
#[allow(dead_code, reason = "Only the GPUI frontend queues several files")]
pub fn pick_media_files(title: &str) -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter("Media", &MEDIA_FILTER)
        .add_filter("All files", &["*"])
        .pick_files()
        .unwrap_or_default()
}

/// Every fixed transcription language, sorted by its name in the UI language.
pub fn language_options(language: Language) -> Vec<(TranscriptionLanguage, &'static str)> {
    let mut options: Vec<_> = TranscriptionLanguage::spoken()
        .map(|spoken| (spoken, i18n::language_name(language, spoken.identifier())))
        .collect();
    options.sort_by_cached_key(|(_, name)| {
        name.to_lowercase()
            .replace('á', "a")
            .replace('é', "e")
            .replace('í', "i")
            .replace('ó', "o")
            .replace('ú', "u")
    });
    options
}

pub fn input_name(input: Option<PathBuf>, language: Language) -> String {
    input.map_or_else(
        || text(language, "choose-a-file").to_owned(),
        |path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            )
        },
    )
}

pub fn ui_stage_label(language: Language, stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => text(language, "getting-ready"),
        Stage::DownloadingSource => text(language, "retrieving-video"),
        Stage::Allocating => text(language, "starting-transcription-service"),
        Stage::Uploading => text(language, "sending-your-file"),
        Stage::Installing => text(language, "preparing-transcription"),
        Stage::Transcribing => text(language, "creating-transcript"),
        Stage::Downloading => text(language, "saving-transcript"),
        Stage::CleaningUp => text(language, "finishing-up"),
        Stage::Complete => text(language, "transcript-ready"),
        Stage::Failed => text(language, "something-went-wrong"),
        Stage::Cancelled => text(language, "transcription-cancelled"),
    }
}

pub fn pipeline_note(language: Language, stage: Stage) -> &'static str {
    match stage {
        Stage::DownloadingSource => text(language, "retrieving-selected-video"),
        Stage::Allocating => text(language, "starting-secure-temporary-session"),
        Stage::Uploading => text(language, "sending-media-for-processing"),
        Stage::Installing => text(language, "preparing-transcription-tools"),
        Stage::Transcribing => text(language, "converting-speech-to-text"),
        Stage::Downloading => text(language, "saving-transcript-beside-file"),
        Stage::CleaningUp => text(language, "closing-temporary-session"),
        _ => "",
    }
}

pub fn format_media(language: Language, seconds: f64) -> String {
    text(language, "for-media").replace("{ $duration }", &job::format_time(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stays_running_until_cleanup_finishes() {
        let mut status = JobStatus::ready(Language::English);
        status.begin(Language::English);
        status.cancelling = true;
        status.apply(JobEvent::Stage(Stage::CleaningUp), Language::English);
        assert!(status.running);
        status.apply(
            JobEvent::CleanupWarning("Runtime needs manual release".to_owned()),
            Language::English,
        );
        status.apply(JobEvent::Cancelled, Language::English);
        assert!(!status.running);
        assert_eq!(status.stage, Stage::Cancelled);
        assert!(status.cleanup_warning.is_some());
        assert_eq!(status.error, None);
    }

    #[test]
    fn completed_transcript_is_available_until_the_next_job() {
        let mut status = JobStatus::ready(Language::English);
        let path = PathBuf::from("transcript with spaces.txt");
        status.begin(Language::English);
        assert_eq!(status.transcript, None);
        status.apply(JobEvent::Finished(Ok(path.clone())), Language::English);
        status.apply(
            JobEvent::Log("Cleanup warning".to_owned()),
            Language::English,
        );
        assert_eq!(status.transcript, Some(path));
        assert_eq!(status.stage, Stage::Complete);
        status.open_error = Some("No editor".to_owned());
        status.begin(Language::English);
        assert_eq!(status.transcript, None);
        assert_eq!(status.open_error, None);
    }

    #[test]
    fn failure_remains_visible_after_cleanup_and_later_logs() {
        let mut status = JobStatus::ready(Language::English);
        status.begin(Language::English);
        status.apply(JobEvent::Stage(Stage::Allocating), Language::English);
        status.apply(JobEvent::Stage(Stage::CleaningUp), Language::English);
        status.apply(
            JobEvent::Finished(Err("Colab authentication required".to_owned())),
            Language::English,
        );
        for _ in 0..10 {
            status.apply(
                JobEvent::Log("Later diagnostic".to_owned()),
                Language::English,
            );
        }
        assert_eq!(
            status.error.as_deref(),
            Some("Colab authentication required")
        );
        assert_eq!(status.stage, Stage::Failed);
        assert!(!status.running);
        status.begin(Language::English);
        assert_eq!(status.error, None);
    }
}
