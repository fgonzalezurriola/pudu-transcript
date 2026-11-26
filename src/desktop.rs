//! Desktop helpers that do not depend on GPUI: the native file chooser and
//! the labels shared by the queue view.

use std::path::PathBuf;

use crate::i18n::{self, Language, text};
use crate::job::{Stage, TranscriptionLanguage};

const MEDIA_FILTER: [&str; 11] = [
    "mp3", "wav", "m4a", "aac", "ogg", "flac", "opus", "mp4", "mkv", "mov", "webm",
];

/// Choose any number of media files. An "All files" filter keeps other
/// formats that ffmpeg can read within reach.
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

pub fn ui_stage_label(language: Language, stage: Stage) -> &'static str {
    match stage {
        Stage::DownloadingSource => text(language, "retrieving-video"),
        Stage::Allocating => text(language, "starting-transcription-service"),
        Stage::Uploading => text(language, "sending-your-file"),
        Stage::Installing => text(language, "preparing-transcription"),
        Stage::Transcribing => text(language, "creating-transcript"),
        Stage::Downloading => text(language, "saving-transcript"),
        Stage::CleaningUp => text(language, "finishing-up"),
        Stage::Complete => text(language, "transcript-ready"),
        Stage::Failed => text(language, "something-went-wrong"),
    }
}
