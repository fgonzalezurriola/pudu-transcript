//! The desktop queue: the sources the person added, and the state of the run
//! that transcribes them on one shared Colab runtime.

use std::path::{Path, PathBuf};

use crate::job::{
    Cancellation, JobEvent, JobSource, QueueEvent, QueueItem, QueueRequest, ResolvedLink, Stage,
    TimeEstimate, TranscriptionLanguage, WhisperModel,
};

/// Media extensions accepted from a dropped folder. Files dropped or chosen
/// one by one are accepted whatever their extension.
pub const MEDIA_EXTENSIONS: [&str; 16] = [
    "mp3", "wav", "m4a", "aac", "ogg", "oga", "flac", "opus", "wma", "mp4", "m4v", "mkv", "mov",
    "webm", "avi", "mpeg",
];

const LOG_LIMIT: usize = 200;

pub type ItemId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    File(PathBuf),
    Link {
        url: String,
        title: Option<String>,
        duration: Option<f64>,
        playlist: Option<String>,
    },
}

impl Media {
    fn source(&self) -> JobSource {
        match self {
            Self::File(path) => JobSource::Local(path.clone()),
            Self::Link { url, .. } => JobSource::Url(url.clone()),
        }
    }

    fn key(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Link { url, .. } => url.clone(),
        }
    }

    pub const fn is_link(&self) -> bool {
        matches!(self, Self::Link { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Reading the link's metadata.
    Resolving,
    /// The link could not be read; it cannot be transcribed.
    Unresolved(String),
    /// Transcribed by the next run.
    Ready,
    /// Part of the current run and not started.
    Waiting,
    Working(Stage),
    /// A skip was requested while it was working.
    Skipping,
    Done(PathBuf),
    Failed(String),
    Skipped,
}

impl State {
    pub const fn is_finished(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Failed(_) | Self::Skipped)
    }

    /// How far this source is, from 0 to 1, within a run.
    fn progress(&self) -> f32 {
        match self {
            Self::Working(stage) => f32::from(stage.progress()) / 100.,
            Self::Skipping => 0.9,
            state if state.is_finished() => 1.,
            _ => 0.,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub media: Media,
    pub state: State,
    pub estimate: Option<TimeEstimate>,
    pub logs: Vec<String>,
    pub warning: Option<String>,
    /// A link to one video that also names a playlist.
    pub in_playlist: bool,
    pub open_error: Option<String>,
    skip: Cancellation,
}

impl Item {
    /// The name to show: a file name, a video title, or the link itself.
    pub fn title(&self) -> String {
        match &self.media {
            Media::File(path) => file_name(path),
            Media::Link { url, title, .. } => title.clone().unwrap_or_else(|| url.clone()),
        }
    }
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[derive(Debug)]
struct Run {
    members: Vec<ItemId>,
    cancellation: Cancellation,
    cancelling: bool,
    releasing: bool,
}

/// How the current or last run is going.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
    /// From 0 to 1.
    pub progress: f32,
    /// Estimated seconds of transcription left, when every remaining source
    /// has an estimate.
    pub remaining_seconds: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Queue {
    items: Vec<Item>,
    next_id: ItemId,
    run: Option<Run>,
    /// The members of the last run, kept for its summary.
    last_run: Vec<ItemId>,
    /// A warning about releasing the runtime, kept until the next run.
    pub runtime_warning: Option<String>,
    pub activity: Vec<String>,
}

impl Queue {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    fn item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    pub const fn is_running(&self) -> bool {
        self.run.is_some()
    }

    pub fn is_cancelling(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.cancelling)
    }

    pub fn is_releasing(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.releasing)
    }

    pub fn is_resolving(&self) -> bool {
        self.items.iter().any(|item| item.state == State::Resolving)
    }

    /// Sources the next run would transcribe.
    pub fn ready(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.state == State::Ready)
    }

    pub fn has_finished_items(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.state.is_finished() || matches!(item.state, State::Unresolved(_)))
    }

    fn contains(&self, media: &Media) -> bool {
        let key = media.key();
        self.items.iter().any(|item| {
            !item.state.is_finished()
                && !matches!(item.state, State::Unresolved(_))
                && item.media.key() == key
        })
    }

    fn push(&mut self, media: Media, state: State) -> ItemId {
        self.next_id += 1;
        self.items.push(Item {
            id: self.next_id,
            media,
            state,
            estimate: None,
            logs: Vec::new(),
            warning: None,
            in_playlist: false,
            open_error: None,
            skip: Cancellation::default(),
        });
        self.next_id
    }

    /// Add files, and the media files directly inside dropped folders,
    /// skipping any already waiting in the queue.
    pub fn add_files(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                let mut entries: Vec<_> = std::fs::read_dir(&path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_file() && is_media(path))
                    .collect();
                entries.sort();
                files.extend(entries);
            } else if path.is_file() {
                files.push(path);
            }
        }
        let mut added = 0;
        for path in files {
            let media = Media::File(path);
            if !self.contains(&media) {
                self.push(media, State::Ready);
                added += 1;
            }
        }
        added
    }

    /// Add a link whose metadata is being read.
    pub fn add_link(&mut self, url: &str) -> Option<ItemId> {
        let media = Media::Link {
            url: url.to_owned(),
            title: None,
            duration: None,
            playlist: None,
        };
        (!self.contains(&media)).then(|| self.push(media, State::Resolving))
    }

    /// Replace a resolving link with the media it refers to, and return the
    /// added items.
    pub fn resolve(&mut self, id: ItemId, result: Result<ResolvedLink, String>) -> Vec<ItemId> {
        let Some(position) = self.items.iter().position(|item| item.id == id) else {
            return Vec::new();
        };
        if self.items[position].state != State::Resolving {
            return Vec::new();
        }
        let link = match result {
            Ok(link) => link,
            Err(error) => {
                self.items[position].state = State::Unresolved(error);
                return Vec::new();
            }
        };
        let placeholder = self.items.remove(position);
        // A checked playlist video keeps its playlist's name.
        let known_playlist = match placeholder.media {
            Media::Link { playlist, .. } => playlist,
            Media::File(_) => None,
        };
        let playlist = link
            .playlist
            .as_ref()
            .and_then(|playlist| playlist.title.clone())
            .or(known_playlist);
        let mut added = Vec::new();
        for entry in link.entries {
            let media = Media::Link {
                url: entry.url,
                title: entry.title,
                duration: entry.duration,
                playlist: playlist.clone(),
            };
            if self.contains(&media) {
                continue;
            }
            self.next_id += 1;
            let item = Item {
                id: if added.is_empty() {
                    placeholder.id
                } else {
                    self.next_id
                },
                media,
                state: State::Ready,
                estimate: None,
                logs: Vec::new(),
                warning: None,
                in_playlist: link.belongs_to_playlist,
                open_error: None,
                skip: Cancellation::default(),
            };
            added.push(item.id);
            self.items.insert(position + added.len() - 1, item);
        }
        added
    }

    /// Read a playlist video's own metadata again when the playlist listed it
    /// without a title, which is how private and removed videos appear.
    pub fn check(&mut self, id: ItemId) -> Option<String> {
        let item = self.item_mut(id)?;
        let Media::Link {
            url, title: None, ..
        } = &item.media
        else {
            return None;
        };
        if item.state != State::Ready {
            return None;
        }
        let url = url.clone();
        item.state = State::Resolving;
        Some(url)
    }

    /// Turn a link to a video in a playlist back into a resolving link, so the
    /// whole playlist can replace it.
    pub fn expand_playlist(&mut self, id: ItemId) -> Option<String> {
        let item = self.item_mut(id)?;
        let Media::Link { url, .. } = &item.media else {
            return None;
        };
        if !item.in_playlist || item.state != State::Ready {
            return None;
        }
        let url = url.clone();
        item.state = State::Resolving;
        item.in_playlist = false;
        Some(url)
    }

    /// Remove a source that is not part of the current run.
    pub fn remove(&mut self, id: ItemId) {
        let in_run = self
            .run
            .as_ref()
            .is_some_and(|run| run.members.contains(&id));
        if !in_run {
            self.items.retain(|item| item.id != id);
        }
    }

    /// Skip a source of the current run.
    pub fn skip(&mut self, id: ItemId) {
        let Some(item) = self.item_mut(id) else {
            return;
        };
        item.skip.cancel();
        item.state = match item.state {
            State::Waiting => State::Skipped,
            State::Working(_) => State::Skipping,
            ref state => state.clone(),
        };
    }

    /// Queue every failed source again.
    pub fn retry_failed(&mut self) {
        let failed: Vec<_> = self
            .items
            .iter()
            .filter(|item| matches!(item.state, State::Failed(_)))
            .map(|item| item.id)
            .collect();
        for id in failed {
            self.retry(id);
        }
    }

    pub fn has_failed_items(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item.state, State::Failed(_)))
    }

    /// Queue a failed or skipped source again.
    pub fn retry(&mut self, id: ItemId) {
        if let Some(item) = self.item_mut(id)
            && matches!(item.state, State::Failed(_) | State::Skipped)
        {
            item.state = State::Ready;
            item.warning = None;
            item.estimate = None;
        }
    }

    /// Remove everything that is not waiting for the next run.
    pub fn clear_finished(&mut self) {
        self.items.retain(|item| {
            !item.state.is_finished() && !matches!(item.state, State::Unresolved(_))
        });
        self.last_run.clear();
    }

    /// Start transcribing every ready source.
    pub fn start(
        &mut self,
        model: WhisperModel,
        language: TranscriptionLanguage,
    ) -> Option<(QueueRequest, Cancellation)> {
        if self.run.is_some() {
            return None;
        }
        let cancellation = Cancellation::default();
        let mut members = Vec::new();
        let mut items = Vec::new();
        for item in &mut self.items {
            if item.state != State::Ready {
                continue;
            }
            item.state = State::Waiting;
            item.skip = cancellation.child();
            item.logs.clear();
            item.warning = None;
            item.estimate = None;
            item.open_error = None;
            members.push(item.id);
            items.push(QueueItem {
                source: item.media.source(),
                skip: item.skip.clone(),
            });
        }
        if members.is_empty() {
            return None;
        }
        self.runtime_warning = None;
        self.last_run.clone_from(&members);
        self.run = Some(Run {
            members,
            cancellation: cancellation.clone(),
            cancelling: false,
            releasing: false,
        });
        Some((
            QueueRequest {
                items,
                model,
                language,
            },
            cancellation,
        ))
    }

    pub fn cancel(&mut self) {
        if let Some(run) = &mut self.run {
            run.cancellation.cancel();
            run.cancelling = true;
            for id in run.members.clone() {
                if let Some(item) = self.item_mut(id) {
                    if item.state == State::Waiting {
                        item.state = State::Skipped;
                    } else if matches!(item.state, State::Working(_)) {
                        item.state = State::Skipping;
                    }
                }
            }
        }
    }

    fn log(&mut self, line: String) {
        self.activity.push(line);
        if self.activity.len() > LOG_LIMIT {
            self.activity.drain(..self.activity.len() - LOG_LIMIT);
        }
    }

    pub fn apply(&mut self, event: QueueEvent) {
        let Some(run) = &mut self.run else {
            return;
        };
        match event {
            QueueEvent::Item(position, event) => {
                let Some(&id) = run.members.get(position) else {
                    return;
                };
                self.apply_item(id, event);
            }
            QueueEvent::Runtime(JobEvent::Stage(Stage::CleaningUp)) => run.releasing = true,
            QueueEvent::Runtime(JobEvent::CleanupWarning(warning)) => {
                self.runtime_warning = Some(warning.clone());
                self.log(warning);
            }
            QueueEvent::Runtime(JobEvent::Log(line)) => self.log(line),
            QueueEvent::Runtime(_) => {}
            QueueEvent::Finished => {
                let run = self.run.take().expect("a run is active");
                // Sources the runner never reached still need an outcome.
                for id in run.members {
                    if let Some(item) = self.item_mut(id)
                        && !item.state.is_finished()
                    {
                        item.state = State::Skipped;
                    }
                }
            }
        }
    }

    fn apply_item(&mut self, id: ItemId, event: JobEvent) {
        let Some(item) = self.item_mut(id) else {
            return;
        };
        let title = item.title();
        let mut log = None;
        match event {
            JobEvent::Stage(Stage::Complete | Stage::Failed | Stage::Cancelled) => {}
            JobEvent::Stage(stage) => {
                if !matches!(item.state, State::Skipping | State::Skipped) {
                    item.state = State::Working(stage);
                }
            }
            JobEvent::Log(line) => {
                item.logs.push(line.clone());
                log = Some(line);
            }
            JobEvent::CleanupWarning(warning) => {
                item.logs.push(warning.clone());
                item.warning = Some(warning.clone());
                log = Some(warning);
            }
            JobEvent::Estimate(estimate) => item.estimate = Some(estimate),
            JobEvent::Cancelled => item.state = State::Skipped,
            JobEvent::Finished(Ok(path)) => {
                log = Some(format!("Saved to {}", path.display()));
                item.state = State::Done(path);
            }
            JobEvent::Finished(Err(error)) => {
                item.logs.push(error.clone());
                log = Some(error.clone());
                item.state = State::Failed(error);
            }
        }
        if let Some(line) = log {
            self.log(format!("{title}: {line}"));
        }
    }

    /// The current run, or the last one when idle. `processing_factor` turns a
    /// link's known duration into an estimate before its upload.
    pub fn summary(&self, processing_factor: f64) -> Option<Summary> {
        let members = self.run.as_ref().map_or(&self.last_run, |run| &run.members);
        let items: Vec<_> = members.iter().filter_map(|id| self.item(*id)).collect();
        if items.is_empty() {
            return None;
        }
        let count =
            |wanted: fn(&State) -> bool| items.iter().filter(|item| wanted(&item.state)).count();
        #[allow(
            clippy::cast_precision_loss,
            reason = "A queue holds far fewer than 2^23 items"
        )]
        let progress =
            items.iter().map(|item| item.state.progress()).sum::<f32>() / items.len() as f32;
        let remaining_seconds = items
            .iter()
            .filter(|item| !item.state.is_finished())
            .map(|item| {
                let known = match &item.media {
                    Media::Link {
                        duration: Some(seconds),
                        ..
                    } => Some(seconds * processing_factor),
                    _ => None,
                };
                item.estimate
                    .map(|estimate| estimate.processing_seconds)
                    .or(known)
                    .map(|seconds| match item.state {
                        State::Working(Stage::Downloading | Stage::CleaningUp) => 0.,
                        _ => seconds,
                    })
            })
            .sum::<Option<f64>>();
        Some(Summary {
            total: items.len(),
            done: count(|state| matches!(state, State::Done(_))),
            failed: count(|state| matches!(state, State::Failed(_))),
            skipped: count(|state| matches!(state, State::Skipped)),
            progress,
            remaining_seconds,
        })
    }

    /// The source the runtime is working on.
    pub fn active(&self) -> Option<&Item> {
        let run = self.run.as_ref()?;
        run.members
            .iter()
            .filter_map(|id| self.item(*id))
            .find(|item| {
                matches!(
                    item.state,
                    State::Working(
                        Stage::Allocating
                            | Stage::Uploading
                            | Stage::Installing
                            | Stage::Transcribing
                            | Stage::Downloading
                    )
                )
            })
    }

    pub fn set_open_error(&mut self, id: ItemId, error: Option<String>) {
        if let Some(item) = self.item_mut(id) {
            item.open_error = error;
        }
    }
}

pub fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MEDIA_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

/// Split pasted text into the http(s) links it contains, in order.
pub fn links_in(text: &str) -> (Vec<String>, usize) {
    let mut links = Vec::new();
    let mut ignored = 0;
    for word in text.split_whitespace() {
        let word =
            word.trim_matches(|ch: char| matches!(ch, '<' | '>' | '"' | '\'' | ',' | '(' | ')'));
        if word.is_empty() {
            continue;
        }
        if word.starts_with("https://") || word.starts_with("http://") {
            if !links.iter().any(|link| link == word) {
                links.push(word.to_owned());
            }
        } else {
            ignored += 1;
        }
    }
    (links, ignored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::{LinkEntry, PlaylistInfo};

    fn link(url: &str, title: &str) -> LinkEntry {
        LinkEntry {
            url: url.to_owned(),
            title: Some(title.to_owned()),
            duration: Some(60.),
        }
    }

    fn files(names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let directory = tempfile::tempdir().unwrap();
        let paths = names
            .iter()
            .map(|name| {
                let path = directory.path().join(name);
                std::fs::write(&path, "media").unwrap();
                path
            })
            .collect();
        (directory, paths)
    }

    #[test]
    fn pasted_text_yields_each_link_once() {
        let (links, ignored) = links_in(
            "https://a.test/1\n  <https://a.test/2>, notes https://a.test/1\nhttp://b.test",
        );
        assert_eq!(
            links,
            ["https://a.test/1", "https://a.test/2", "http://b.test"]
        );
        assert_eq!(ignored, 1);
    }

    #[test]
    fn folders_add_their_media_and_duplicates_are_skipped() {
        let (directory, paths) = files(&["b.mp3", "a.MKV", "notes.txt"]);
        let mut queue = Queue::default();
        assert_eq!(queue.add_files([directory.path().to_path_buf()]), 2);
        assert_eq!(queue.add_files(paths.clone()), 1);
        let titles: Vec<_> = queue.items().iter().map(Item::title).collect();
        assert_eq!(titles, ["a.MKV", "b.mp3", "notes.txt"]);
    }

    #[test]
    fn a_playlist_link_becomes_its_videos_in_place() {
        let (_directory, paths) = files(&["first.mp3", "last.mp3"]);
        let mut queue = Queue::default();
        queue.add_files([paths[0].clone()]);
        let id = queue
            .add_link("https://www.youtube.com/playlist?list=PL")
            .unwrap();
        queue.add_files([paths[1].clone()]);
        assert!(queue.is_resolving());
        let added = queue.resolve(
            id,
            Ok(ResolvedLink {
                entries: vec![link("https://v/1", "One"), link("https://v/2", "Two")],
                playlist: Some(PlaylistInfo {
                    title: Some("Talks".to_owned()),
                    total: 2,
                }),
                belongs_to_playlist: false,
            }),
        );
        assert_eq!(added.len(), 2);
        let titles: Vec<_> = queue.items().iter().map(Item::title).collect();
        assert_eq!(titles, ["first.mp3", "One", "Two", "last.mp3"]);
        assert_eq!(added[0], id);
        // Only untitled videos are checked again.
        assert_eq!(queue.check(added[0]), None);
        assert!(!queue.is_resolving());
        assert!(matches!(
            &queue.items()[1].media,
            Media::Link { playlist: Some(name), .. } if name == "Talks"
        ));
    }

    #[test]
    fn an_untitled_playlist_video_is_checked_and_keeps_its_playlist() {
        let mut queue = Queue::default();
        let id = queue.add_link("https://y/playlist?list=PL").unwrap();
        let untitled = LinkEntry {
            url: "https://y/watch?v=private".to_owned(),
            title: None,
            duration: None,
        };
        let added = queue.resolve(
            id,
            Ok(ResolvedLink {
                entries: vec![link("https://y/watch?v=1", "One"), untitled.clone()],
                playlist: Some(PlaylistInfo {
                    title: Some("Talks".to_owned()),
                    total: 2,
                }),
                belongs_to_playlist: false,
            }),
        );
        let url = queue.check(added[1]).unwrap();
        assert_eq!(url, untitled.url);
        assert!(queue.is_resolving());
        queue.resolve(
            added[1],
            Ok(ResolvedLink {
                entries: vec![link(&url, "Found")],
                playlist: None,
                belongs_to_playlist: false,
            }),
        );
        let item = queue.item(added[1]).unwrap();
        assert_eq!(item.title(), "Found");
        assert!(matches!(&item.media, Media::Link { playlist: Some(name), .. } if name == "Talks"));

        queue.check(added[0]);
        assert_eq!(queue.item(added[0]).unwrap().state, State::Ready);
        let private = queue.add_link("https://y/watch?v=gone").unwrap();
        queue.resolve(private, Err("Private video".to_owned()));
        assert_eq!(
            queue.item(private).unwrap().state,
            State::Unresolved("Private video".to_owned())
        );
    }

    #[test]
    fn a_video_in_a_playlist_can_expand_into_the_playlist() {
        let mut queue = Queue::default();
        let id = queue.add_link("https://y/watch?v=1&list=PL").unwrap();
        queue.resolve(
            id,
            Ok(ResolvedLink {
                entries: vec![link("https://y/watch?v=1", "One")],
                playlist: None,
                belongs_to_playlist: true,
            }),
        );
        assert!(queue.items()[0].in_playlist);
        assert_eq!(
            queue.expand_playlist(id).as_deref(),
            Some("https://y/watch?v=1")
        );
        assert_eq!(queue.items()[0].state, State::Resolving);

        let failed = queue.add_link("https://bad.test").unwrap();
        queue.resolve(failed, Err("Unsupported URL".to_owned()));
        assert_eq!(
            queue.item(failed).unwrap().state,
            State::Unresolved("Unsupported URL".to_owned())
        );
    }

    #[test]
    fn a_run_reports_each_source_and_its_summary() {
        let (_directory, paths) = files(&["a.mp3", "b.mp3", "c.mp3"]);
        let mut queue = Queue::default();
        queue.add_files(paths);
        let (request, _) = queue
            .start(WhisperModel::LargeV3Turbo, TranscriptionLanguage::SPANISH)
            .unwrap();
        assert_eq!(request.items.len(), 3);
        assert!(
            queue
                .start(WhisperModel::LargeV3, TranscriptionLanguage::DETECT)
                .is_none()
        );
        let [a, b, c] = [0, 1, 2].map(|index| queue.items()[index].id);

        queue.apply(QueueEvent::Item(0, JobEvent::Stage(Stage::Transcribing)));
        queue.apply(QueueEvent::Item(
            0,
            JobEvent::Estimate(TimeEstimate {
                media_seconds: 600.,
                processing_seconds: 30.,
            }),
        ));
        assert_eq!(queue.active().map(|item| item.id), Some(a));
        queue.skip(c);
        assert_eq!(queue.item(c).unwrap().state, State::Skipped);
        let summary = queue.summary(0.05).unwrap();
        assert_eq!((summary.total, summary.skipped), (3, 1));
        assert!((summary.progress - (0.7 + 1.) / 3.).abs() < 1e-6);
        assert_eq!(summary.remaining_seconds, None);

        queue.apply(QueueEvent::Item(
            0,
            JobEvent::Finished(Ok(PathBuf::from("a.txt"))),
        ));
        queue.apply(QueueEvent::Item(1, JobEvent::Stage(Stage::Failed)));
        queue.apply(QueueEvent::Item(
            1,
            JobEvent::Finished(Err("exec failed".to_owned())),
        ));
        queue.apply(QueueEvent::Item(2, JobEvent::Cancelled));
        queue.apply(QueueEvent::Runtime(JobEvent::Stage(Stage::CleaningUp)));
        assert!(queue.is_releasing());
        queue.apply(QueueEvent::Runtime(JobEvent::CleanupWarning(
            "stop failed".to_owned(),
        )));
        queue.apply(QueueEvent::Finished);

        assert!(!queue.is_running());
        assert_eq!(
            queue.item(a).unwrap().state,
            State::Done(PathBuf::from("a.txt"))
        );
        assert_eq!(
            queue.item(b).unwrap().state,
            State::Failed("exec failed".to_owned())
        );
        let summary = queue.summary(0.05).unwrap();
        assert_eq!(
            (
                summary.done,
                summary.failed,
                summary.skipped,
                summary.progress
            ),
            (1, 1, 1, 1.)
        );
        assert_eq!(queue.runtime_warning.as_deref(), Some("stop failed"));
        assert!(
            queue
                .activity
                .iter()
                .any(|line| line == "b.mp3: exec failed")
        );

        assert!(queue.has_failed_items());
        queue.retry_failed();
        assert!(!queue.has_failed_items());
        assert_eq!(queue.ready().count(), 1);
        queue.clear_finished();
        assert_eq!(queue.items().len(), 1);
        assert_eq!(queue.summary(0.05), None);
    }

    #[test]
    fn link_durations_estimate_the_time_left_before_upload() {
        let mut queue = Queue::default();
        let id = queue
            .add_link("https://www.youtube.com/playlist?list=PL")
            .unwrap();
        queue.resolve(
            id,
            Ok(ResolvedLink {
                entries: vec![link("https://v/1", "One"), link("https://v/2", "Two")],
                playlist: None,
                belongs_to_playlist: false,
            }),
        );
        queue
            .start(WhisperModel::LargeV3Turbo, TranscriptionLanguage::SPANISH)
            .unwrap();
        queue.apply(QueueEvent::Item(
            0,
            JobEvent::Estimate(TimeEstimate {
                media_seconds: 60.,
                processing_seconds: 10.,
            }),
        ));
        // 10 s measured for the first, 60 s × 0.05 known for the second.
        assert_eq!(queue.summary(0.05).unwrap().remaining_seconds, Some(13.));
    }

    #[test]
    fn cancelling_marks_unstarted_sources_skipped_immediately() {
        let (_directory, paths) = files(&["a.mp3", "b.mp3"]);
        let mut queue = Queue::default();
        queue.add_files(paths);
        let (_, cancellation) = queue
            .start(WhisperModel::LargeV3Turbo, TranscriptionLanguage::SPANISH)
            .unwrap();
        queue.apply(QueueEvent::Item(0, JobEvent::Stage(Stage::Allocating)));
        queue.cancel();
        assert!(cancellation.is_requested());
        assert!(queue.is_cancelling());
        assert_eq!(queue.items()[0].state, State::Skipping);
        assert_eq!(queue.items()[1].state, State::Skipped);
        // A late stage event does not revive a skipped source.
        queue.apply(QueueEvent::Item(0, JobEvent::Stage(Stage::Uploading)));
        assert_eq!(queue.items()[0].state, State::Skipping);
        queue.apply(QueueEvent::Item(0, JobEvent::Cancelled));
        queue.apply(QueueEvent::Finished);
        assert_eq!(queue.items()[0].state, State::Skipped);
        // A source cannot be removed while its run is active, only afterwards.
        let id = queue.items()[0].id;
        queue.remove(id);
        assert_eq!(queue.items().len(), 1);
    }
}
