mod i18n;
mod job;

use std::path::PathBuf;
use std::thread;

use base64::Engine as _;
use dioxus::desktop::{Config, WindowBuilder};
use dioxus::prelude::*;
use futures_util::StreamExt as _;
use i18n::{Language, text};
use job::{JobEvent, JobRequest, JobSource, Stage, TimeEstimate, WhisperModel};

const CSS: &str = include_str!("../assets/main.css");
const LOGO: &[u8] = include_bytes!("../logo.png");

fn main() {
    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            Config::new().with_menu(None).with_window(
                WindowBuilder::new()
                    .with_title("Pudu Transcript")
                    .with_inner_size(dioxus::desktop::LogicalSize::new(1100.0, 780.0))
                    .with_min_inner_size(dioxus::desktop::LogicalSize::new(640.0, 600.0)),
            ),
        )
        .launch(App);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    Local,
    Url,
}

#[derive(Clone, Debug, PartialEq)]
struct JobStatus {
    stage: Stage,
    running: bool,
    logs: Vec<String>,
    error: Option<String>,
    estimate: Option<TimeEstimate>,
}

impl JobStatus {
    fn ready(language: Language) -> Self {
        Self {
            stage: Stage::Queued,
            running: false,
            logs: vec![text(language, "ready-for-source").to_owned()],
            error: None,
            estimate: None,
        }
    }

    fn begin(&mut self, language: Language) {
        self.stage = Stage::Queued;
        self.running = true;
        self.logs = vec![text(language, "job-accepted").to_owned()];
        self.estimate = None;
        self.error = None;
    }

    fn apply(&mut self, event: JobEvent, language: Language) {
        match event {
            JobEvent::Stage(next) => self.stage = next,
            JobEvent::Log(line) => self.logs.push(line),
            JobEvent::Estimate(value) => self.estimate = Some(value),
            JobEvent::Finished(outcome) => {
                self.running = false;
                match outcome {
                    Ok(path) => {
                        self.stage = Stage::Complete;
                        self.logs.push(format!(
                            "{} {}",
                            text(language, "saved-to"),
                            path.display()
                        ));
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

#[derive(Clone, PartialEq)]
struct UiState {
    language: Signal<Language>,
    input: Signal<Option<PathBuf>>,
    url: Signal<String>,
    source_mode: Signal<SourceMode>,
    model: Signal<WhisperModel>,
    job: Signal<JobStatus>,
    events: Coroutine<JobEvent>,
    colab_ready: bool,
    yt_dlp_ready: bool,
    deno_ready: bool,
}

impl UiState {
    fn language(&self) -> Language {
        (self.language)()
    }

    fn text(&self, key: &'static str) -> &'static str {
        text(self.language(), key)
    }

    fn input(&self) -> Option<PathBuf> {
        (self.input)()
    }

    fn model(&self) -> WhisperModel {
        (self.model)()
    }

    fn url(&self) -> String {
        (self.url)()
    }

    fn source_mode(&self) -> SourceMode {
        (self.source_mode)()
    }

    fn source_is_ready(&self) -> bool {
        match self.source_mode() {
            SourceMode::Local => self.input().is_some(),
            SourceMode::Url => {
                let url = self.url();
                url.starts_with("https://") || url.starts_with("http://")
            }
        }
    }

    fn stage(&self) -> Stage {
        (self.job)().stage
    }

    fn running(&self) -> bool {
        (self.job)().running
    }

    fn logs(&self) -> Vec<String> {
        (self.job)().logs
    }

    fn estimate(&self) -> Option<TimeEstimate> {
        (self.job)().estimate
    }

    fn has_run(&self) -> bool {
        self.running() || self.stage() != Stage::Queued
    }
}

#[component]
fn App() -> Element {
    let language = use_signal(Language::from_system);
    let initial_language = language();
    let mut job = use_signal(|| JobStatus::ready(initial_language));
    let input = use_signal(|| None::<PathBuf>);
    let url = use_signal(String::new);
    let source_mode = use_signal(|| SourceMode::Local);
    let model = use_signal(|| WhisperModel::LargeV3Turbo);
    let capabilities = use_hook(job::capabilities);
    let colab_ready = capabilities.colab;
    let yt_dlp_ready = capabilities.yt_dlp;
    let deno_ready = capabilities.deno;
    let logo = use_hook(|| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(LOGO)
        )
    });
    let events = use_coroutine(
        move |mut receiver: UnboundedReceiver<JobEvent>| async move {
            while let Some(event) = receiver.next().await {
                job.write().apply(event, language());
            }
        },
    );

    let mut state = UiState {
        language,
        input,
        url,
        source_mode,
        model,
        job,
        events,
        colab_ready,
        yt_dlp_ready,
        deno_ready,
    };

    let progress = state.stage().progress();
    let mut show_settings = use_signal(|| false);
    let settings_label = state.text("settings");
    let logo_alt = state.text("app-logo-alt");
    let progress_label = format!("{progress}% {}", state.text("complete"));

    rsx! {
        style { {CSS} }
        div { class: "app",
            div { class: "settings-area",
                button {
                    class: "settings-button",
                    title: settings_label,
                    aria_label: settings_label,
                    onclick: move |_| show_settings.set(!show_settings()),
                    svg {
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "1.8",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M12 15.5a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z" }
                        path { d: "M19.4 15a1.7 1.7 0 0 0 .34 1.88l.06.06-1.7 1.7-.06-.06a1.7 1.7 0 0 0-1.88-.34 1.7 1.7 0 0 0-1.03 1.56V20h-2.4v-.2a1.7 1.7 0 0 0-1.03-1.56 1.7 1.7 0 0 0-1.88.34l-.06.06-1.7-1.7.06-.06A1.7 1.7 0 0 0 8.46 15a1.7 1.7 0 0 0-1.56-1.03H6.7v-2.4h.2A1.7 1.7 0 0 0 8.46 10a1.7 1.7 0 0 0-.34-1.88l-.06-.06 1.7-1.7.06.06a1.7 1.7 0 0 0 1.88.34A1.7 1.7 0 0 0 12.73 5.2V5h2.4v.2a1.7 1.7 0 0 0 1.03 1.56 1.7 1.7 0 0 0 1.88-.34l.06-.06 1.7 1.7-.06.06a1.7 1.7 0 0 0-.34 1.88 1.7 1.7 0 0 0 1.56 1.03h.2v2.4h-.2A1.7 1.7 0 0 0 19.4 15Z" }
                    }
                }
                if show_settings() {
                    div { class: "settings-menu",
                        strong { {state.text("language")} }
                        button {
                            class: if state.language() == Language::English { "language-option selected" } else { "language-option" },
                            onclick: move |_| state.language.set(Language::English),
                            {state.text("english")}
                        }
                        button {
                            class: if state.language() == Language::Spanish { "language-option selected" } else { "language-option" },
                            onclick: move |_| state.language.set(Language::Spanish),
                            {state.text("spanish")}
                        }
                    }
                }
            }
            div { class: "container",
                // ── Pudú mascot ──
                div { class: "logo-wrap", img { src: "{logo}", alt: logo_alt } }

                // ── Title ──
                h1 { class: "app-title", {state.text("app-title")} }
                p { class: "app-subtitle",
                    {state.text("app-subtitle")}
                }

                // ── Main interaction card ──
                div { class: "main-card",
                    SourcePicker { state: state.clone(), compact: false }
                    ModelPicker { state: state.clone() }
                    StartButton { state: state.clone() }
                }

                // ── Running state: progress + pipeline + logs ──
                if state.has_run() {
                    div { class: "running-section",
                        // Status bar
                        div { class: "status-bar",
                            StatusRing { progress, label: ui_stage_label(state.language(), state.stage()) }
                            div { class: "status-info",
                                strong { "{ui_stage_label(state.language(), state.stage())}" }
                                small { {progress_label} }
                            }
                        }

                        if let Some(error) = (state.job)().error {
                            div { class: "job-error", role: "alert",
                                p { "{error}" }
                            }
                        }

                        details { class: "advanced-card", open: state.stage() == Stage::Failed,
                            summary { {state.text("advanced-details")} }
                            div { class: "advanced-content",
                                div { class: "pipeline-card",
                                    h2 { class: "section-heading", {state.text("progress-details")} }
                                    Pipeline { current: state.stage(), estimate: state.estimate(), language: state.language() }
                                }
                                div { class: "log-card",
                                    h2 { class: "section-heading", {state.text("activity-log")} }
                                    LogView { lines: state.logs() }
                                }
                            }
                        }
                    }
                }

                // ── Privacy disclaimer ──
                aside { class: "privacy-note",
                    strong { {state.text("privacy-notice")} }
                    p {
                        {state.text("privacy-description")}
                    }
                }
            }
        }
    }
}

#[component]
fn SourcePicker(state: UiState, compact: bool) -> Element {
    let has_file = state.input().is_some();
    let language = state.language();
    rsx! {
        div { class: "source-picker",
            div { class: "source-tabs",
                button { class: if state.source_mode() == SourceMode::Local { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.source_mode.set(SourceMode::Local), {state.text("local-file")} }
                button { class: if state.source_mode() == SourceMode::Url { "selected" } else { "" }, disabled: state.running() || !state.yt_dlp_ready, onclick: move |_| state.source_mode.set(SourceMode::Url), {state.text("video-link")} }
            }
            if state.source_mode() == SourceMode::Local {
                button {
                    class: if compact { "dropzone compact" } else { "dropzone" },
                    disabled: state.running(),
                    onclick: move |_| choose_file(state.input),
                    span { class: "file-icon", if has_file { "✓" } else { "↥" } }
                    div { strong { "{input_name(state.input(), language)}" }
                        small { if has_file { {state.text("choose-a-different-file")} } else { {state.text("select-audio-or-video-file")} } }
                    }
                }
            } else {
                div { class: if compact { "url-source compact" } else { "url-source" },
                    span { class: "file-icon", "↗" }
                    div {
                        input {
                            r#type: "url",
                            placeholder: "https://youtube.com/watch?v=…",
                            value: "{state.url()}",
                            disabled: state.running(),
                            oninput: move |event| state.url.set(event.value()),
                        }
                        small { {state.text("paste-link-to-public-video")} }
                    }
                }
            }
        }
    }
}

#[component]
fn ModelPicker(state: UiState) -> Element {
    rsx! {
        div { class: "model-picker",
            div { span { {state.text("transcription-quality")} } small { {state.text("choose-faster-or-more-accurate")} } }
            button { class: if state.model() == WhisperModel::LargeV3Turbo { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set(WhisperModel::LargeV3Turbo), {state.text("faster")} }
            button { class: if state.model() == WhisperModel::LargeV3 { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set(WhisperModel::LargeV3), {state.text("more-accurate")} }
        }
    }
}

#[component]
fn StartButton(state: UiState) -> Element {
    let source_tool_ready = state.source_mode() == SourceMode::Local || state.yt_dlp_ready;
    let can_start =
        state.source_is_ready() && !state.running() && state.colab_ready && source_tool_ready;
    rsx! {
        button {
            class: "start-button",
            disabled: !can_start,
            onclick: move |_| start_job(&state),
            if state.running() { {state.text("transcribing")} } else if !state.colab_ready || !source_tool_ready { {state.text("setup-required")} } else { {state.text("start-transcription")} }
        }
        if !state.colab_ready || !state.yt_dlp_ready || !state.deno_ready {
            p { class: "setup-hint", {state.text("missing-components")} }
            details { class: "setup-details",
                summary { {state.text("technical-setup-details")} }
                p { {state.text("setup-instructions")} }
            }
        }
    }
}

#[component]
fn Pipeline(current: Stage, estimate: Option<TimeEstimate>, language: Language) -> Element {
    let stages = [
        Stage::DownloadingSource,
        Stage::Allocating,
        Stage::Uploading,
        Stage::Installing,
        Stage::Transcribing,
        Stage::Downloading,
        Stage::CleaningUp,
    ];
    let current_progress = current.progress();
    rsx! {
        ol { class: "pipeline-list",
            for (index, stage) in stages.into_iter().enumerate() {
                li { class: if stage.progress() <= current_progress { "passed" } else { "" },
                    span { "{index + 1}" } div { strong { "{ui_stage_label(language, stage)}" } small { "{pipeline_note(language, stage)}" } }
                    if stage == Stage::Transcribing {
                        if let Some(value) = estimate {
                            div { class: "time-estimate",
                                strong { {format!("~{} {}", job::format_time(value.processing_seconds), text(language, "estimated"))} }
                                small { {format_media(language, value.media_seconds)} }
                            }
                        } else {
                            div { class: "time-estimate pending", small { {text(language, "estimate-after-upload")} } }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn LogView(lines: Vec<String>) -> Element {
    rsx! { div { class: "log-view", for line in lines.iter().rev().take(8).rev() { p { span { "›" } " {line}" } } } }
}

#[component]
fn StatusRing(progress: u8, label: &'static str) -> Element {
    rsx! { div { class: "status-ring", style: "--progress: {progress}", div { strong { "{progress}%" } span { "{label}" } } } }
}

fn choose_file(mut input: Signal<Option<PathBuf>>) {
    if let Some(path) = rfd::FileDialog::new()
        .add_filter(
            "Media",
            &[
                "mp3", "wav", "m4a", "aac", "ogg", "flac", "opus", "mp4", "mkv", "mov", "webm",
            ],
        )
        .pick_file()
    {
        input.set(Some(path));
    }
}

fn start_job(ui: &UiState) {
    let source = match ui.source_mode() {
        SourceMode::Local => {
            let Some(input) = ui.input() else { return };
            JobSource::Local(input)
        }
        SourceMode::Url => JobSource::Url(ui.url()),
    };
    let request = JobRequest {
        source,
        model: ui.model(),
    };
    let sender = ui.events.tx();
    let mut job = ui.job;
    job.write().begin(ui.language());
    thread::spawn(move || {
        job::run(&request, |event| {
            let _ = sender.unbounded_send(event);
        });
    });
}

fn input_name(input: Option<PathBuf>, language: Language) -> String {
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

fn ui_stage_label(language: Language, stage: Stage) -> &'static str {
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
    }
}

fn pipeline_note(language: Language, stage: Stage) -> &'static str {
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

fn format_media(language: Language, seconds: f64) -> String {
    text(language, "for-media").replace("{ $duration }", &job::format_time(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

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
