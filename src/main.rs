mod colab;
mod tools;

use std::path::PathBuf;
use std::thread;

use base64::Engine as _;
use colab::{JobEvent, JobRequest, JobSource, Stage, TimeEstimate, WhisperModel};
use dioxus::desktop::{Config, WindowBuilder};
use dioxus::prelude::*;
use futures_util::StreamExt as _;

const CSS: &str = include_str!("../assets/main.css");
const LOGO: &[u8] = include_bytes!("../logo.png");

fn main() {
    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            Config::new().with_menu(None).with_window(
                WindowBuilder::new()
                    .with_title("Pudu Tools")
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
    estimate: Option<TimeEstimate>,
}

impl JobStatus {
    fn ready() -> Self {
        Self {
            stage: Stage::Queued,
            running: false,
            logs: vec!["Ready for a local file or public media URL".to_owned()],
            estimate: None,
        }
    }

    fn begin(&mut self) {
        self.stage = Stage::Queued;
        self.running = true;
        self.logs = vec!["Job accepted — preparing a disposable session".to_owned()];
        self.estimate = None;
    }

    fn apply(&mut self, event: JobEvent) {
        match event {
            JobEvent::Stage(next) => self.stage = next,
            JobEvent::Log(line) => self.logs.push(line),
            JobEvent::Estimate(value) => self.estimate = Some(value),
            JobEvent::Finished(outcome) => {
                self.running = false;
                match outcome {
                    Ok(path) => {
                        self.stage = Stage::Complete;
                        self.logs.push(format!("Saved to {}", path.display()));
                    }
                    Err(error) => {
                        self.stage = Stage::Failed;
                        self.logs.push(error);
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct UiState {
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
    let mut job = use_signal(JobStatus::ready);
    let input = use_signal(|| None::<PathBuf>);
    let url = use_signal(String::new);
    let source_mode = use_signal(|| SourceMode::Local);
    let model = use_signal(|| WhisperModel::LargeV3Turbo);
    let colab_ready = use_hook(colab::colab_is_available);
    let yt_dlp_ready = use_hook(colab::yt_dlp_is_available);
    let deno_ready = use_hook(colab::deno_is_available);
    let logo = use_hook(|| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(LOGO)
        )
    });
    let events = use_coroutine(
        move |mut receiver: UnboundedReceiver<JobEvent>| async move {
            while let Some(event) = receiver.next().await {
                job.write().apply(event);
            }
        },
    );

    let state = UiState {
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

    rsx! {
        style { {CSS} }
        div { class: "app",
            div { class: "container",
                // ── Pudú mascot ──
                div { class: "logo-wrap", img { src: "{logo}", alt: "Sonda pudú" } }

                // ── Title ──
                h1 { class: "app-title", "Pudu Tools" }
                p { class: "app-subtitle",
                    "Turn audio and video into text in a few simple steps."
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
                            StatusRing { progress, label: state.stage().label() }
                            div { class: "status-info",
                                strong { "{ui_stage_label(state.stage())}" }
                                small { "{progress}% complete" }
                            }
                        }

                        details { class: "advanced-card",
                            summary { "Advanced Details" }
                            div { class: "advanced-content",
                                div { class: "pipeline-card",
                                    h2 { class: "section-heading", "Progress Details" }
                                    Pipeline { current: state.stage(), estimate: state.estimate() }
                                }
                                div { class: "log-card",
                                    h2 { class: "section-heading", "Activity Log" }
                                    LogView { lines: state.logs() }
                                }
                            }
                        }
                    }
                }

                // ── Privacy disclaimer ──
                aside { class: "privacy-note",
                    strong { "Privacy Notice" }
                    p {
                        "Transcription uses Google Colab GPUs. Your media is uploaded to a temporary Colab session for processing, so avoid using sensitive, confidential, or personal files."
                    }
                }
            }
        }
    }
}

#[component]
fn SourcePicker(state: UiState, compact: bool) -> Element {
    let has_file = state.input().is_some();
    rsx! {
        div { class: "source-picker",
            div { class: "source-tabs",
                button { class: if state.source_mode() == SourceMode::Local { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.source_mode.set(SourceMode::Local), "Local File" }
                button { class: if state.source_mode() == SourceMode::Url { "selected" } else { "" }, disabled: state.running() || !state.yt_dlp_ready, onclick: move |_| state.source_mode.set(SourceMode::Url), "Video Link" }
            }
            if state.source_mode() == SourceMode::Local {
                button {
                    class: if compact { "dropzone compact" } else { "dropzone" },
                    disabled: state.running(),
                    onclick: move |_| choose_file(state.input),
                    span { class: "file-icon", if has_file { "✓" } else { "↥" } }
                    div { strong { "{input_name(state.input())}" }
                        small { if has_file { "Choose a different file" } else { "Select an audio or video file" } }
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
                        small { "Paste a link to one public video" }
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
            div { span { "Transcription Quality" } small { "Choose faster results or higher accuracy" } }
            button { class: if state.model() == WhisperModel::LargeV3Turbo { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set(WhisperModel::LargeV3Turbo), "Faster" }
            button { class: if state.model() == WhisperModel::LargeV3 { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set(WhisperModel::LargeV3), "More Accurate" }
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
            if state.running() { "Transcribing…" } else if !state.colab_ready || !source_tool_ready { "Setup Required" } else { "Start Transcription" }
        }
        if !state.colab_ready || !state.yt_dlp_ready || !state.deno_ready {
            p { class: "setup-hint", "Some required components are not available." }
            details { class: "setup-details",
                summary { "Technical Setup Details" }
                p { "Run scripts/package-sidecars.sh or install the missing commands on PATH." }
            }
        }
    }
}

#[component]
fn Pipeline(current: Stage, estimate: Option<TimeEstimate>) -> Element {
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
                    span { "{index + 1}" } div { strong { "{ui_stage_label(stage)}" } small { "{pipeline_note(stage)}" } }
                    if stage == Stage::Transcribing {
                        if let Some(value) = estimate {
                            div { class: "time-estimate",
                                strong { "~{colab::format_time(value.processing_seconds)} estimated" }
                                small { "For {colab::format_time(value.media_seconds)} of media" }
                            }
                        } else {
                            div { class: "time-estimate pending", small { "An estimate will appear after upload" } }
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
    job.write().begin();
    thread::spawn(move || {
        colab::run_job(&request, |event| {
            let _ = sender.unbounded_send(event);
        });
    });
}

fn input_name(input: Option<PathBuf>) -> String {
    input.map_or_else(
        || "Choose a File".to_owned(),
        |path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            )
        },
    )
}

const fn ui_stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => "Getting Ready",
        Stage::DownloadingSource => "Retrieving Video",
        Stage::Allocating => "Starting Transcription Service",
        Stage::Uploading => "Sending Your File",
        Stage::Installing => "Preparing Transcription",
        Stage::Transcribing => "Creating Transcript",
        Stage::Downloading => "Saving Transcript",
        Stage::CleaningUp => "Finishing Up",
        Stage::Complete => "Transcript Ready",
        Stage::Failed => "Something Went Wrong",
    }
}

const fn pipeline_note(stage: Stage) -> &'static str {
    match stage {
        Stage::DownloadingSource => "Retrieving the selected video",
        Stage::Allocating => "Starting a secure temporary session",
        Stage::Uploading => "Sending the media for processing",
        Stage::Installing => "Preparing the transcription tools",
        Stage::Transcribing => "Converting speech into text",
        Stage::Downloading => "Saving the transcript beside your file",
        Stage::CleaningUp => "Closing the temporary session",
        _ => "",
    }
}
