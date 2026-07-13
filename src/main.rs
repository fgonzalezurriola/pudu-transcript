mod colab;
mod tools;

use std::path::PathBuf;
use std::thread;

use base64::Engine as _;
use colab::{JobEvent, JobRequest, JobSource, Stage, TimeEstimate};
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
                    .with_title("Sonda — Colab transcription")
                    .with_inner_size(dioxus::desktop::LogicalSize::new(1240.0, 820.0))
                    .with_min_inner_size(dioxus::desktop::LogicalSize::new(900.0, 640.0)),
            ),
        )
        .launch(App);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    Local,
    Url,
}

#[derive(Clone, PartialEq)]
struct UiState {
    input: Signal<Option<PathBuf>>,
    url: Signal<String>,
    source_mode: Signal<SourceMode>,
    model: Signal<String>,
    stage: Signal<Stage>,
    running: Signal<bool>,
    logs: Signal<Vec<String>>,
    estimate: Signal<Option<TimeEstimate>>,
    events: Coroutine<JobEvent>,
    colab_ready: bool,
    yt_dlp_ready: bool,
    deno_ready: bool,
}

impl UiState {
    fn input(&self) -> Option<PathBuf> {
        (self.input)()
    }

    fn model(&self) -> String {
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
        (self.stage)()
    }

    fn running(&self) -> bool {
        (self.running)()
    }

    fn logs(&self) -> Vec<String> {
        (self.logs)()
    }

    fn estimate(&self) -> Option<TimeEstimate> {
        (self.estimate)()
    }
}

#[component]
fn App() -> Element {
    let mut stage = use_signal(|| Stage::Queued);
    let mut running = use_signal(|| false);
    let mut logs = use_signal(|| vec!["Ready for a local file or public media URL".to_owned()]);
    let mut estimate = use_signal(|| None::<TimeEstimate>);
    let input = use_signal(|| None::<PathBuf>);
    let url = use_signal(String::new);
    let source_mode = use_signal(|| SourceMode::Local);
    let model = use_signal(|| "large-v3-turbo".to_owned());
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
                match event {
                    JobEvent::Stage(next) => stage.set(next),
                    JobEvent::Log(line) => logs.write().push(line),
                    JobEvent::Estimate(value) => estimate.set(Some(value)),
                    JobEvent::Finished(outcome) => {
                        running.set(false);
                        match outcome {
                            Ok(path) => logs.write().push(format!("Saved to {}", path.display())),
                            Err(error) => {
                                logs.write().push(error.clone());
                            }
                        }
                    }
                }
            }
        },
    );

    let state = UiState {
        input,
        url,
        source_mode,
        model,
        stage,
        running,
        logs,
        estimate,
        events,
        colab_ready,
        yt_dlp_ready,
        deno_ready,
    };

    rsx! {
        style { {CSS} }
        div { class: "app",
            Sidebar { logo }
            div { class: "workspace", Operations { state } }
        }
    }
}

#[component]
fn Sidebar(logo: String) -> Element {
    rsx! {
        aside { class: "sidebar",
            div { class: "logo-wrap", img { src: "{logo}", alt: "Sonda deer" } }
            nav { aria_label: "Sonda",
                button { class: "nav-item active", span { class: "nav-icon", "↗" } span { "transcribe" } }
                button { class: "nav-item", disabled: true, span { class: "nav-icon", "≡" } span { "history" } }
            }
            div { class: "sidebar-foot", "sonda" }
        }
    }
}

#[component]
fn Operations(state: UiState) -> Element {
    let progress = state.stage().progress();
    rsx! {
        main { class: "operations page",
            section { class: "hero-row",
                div {
                    p { class: "kicker", "GPU TRANSCRIPTION" }
                    h1 { "transcribe anything." }
                    p { class: "lede", "choose a file or paste a link. sonda handles the rest." }
                }
                StatusRing { progress, label: state.stage().label() }
            }
            div { class: "ops-grid",
                section { class: "panel intake",
                    PanelTitle { number: "01", title: "Source" }
                    SourcePicker { state: state.clone(), compact: false }
                    ModelPicker { state: state.clone() }
                    StartButton { state: state.clone() }
                }
                section { class: "panel pipeline",
                    PanelTitle { number: "02", title: "Remote pipeline" }
                    Pipeline { current: state.stage(), estimate: state.estimate() }
                }
                section { class: "panel console",
                    PanelTitle { number: "03", title: "Activity" }
                    LogView { lines: state.logs() }
                }
            }
        }
    }
}

#[component]
fn PanelTitle(number: &'static str, title: &'static str) -> Element {
    rsx! { div { class: "panel-title", span { "{number}" } h2 { "{title}" } } }
}

#[component]
fn SourcePicker(state: UiState, compact: bool) -> Element {
    let has_file = state.input().is_some();
    rsx! {
        div { class: "source-picker",
            div { class: "source-tabs",
                button { class: if state.source_mode() == SourceMode::Local { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.source_mode.set(SourceMode::Local), "LOCAL FILE" }
                button { class: if state.source_mode() == SourceMode::Url { "selected" } else { "" }, disabled: state.running() || !state.yt_dlp_ready, onclick: move |_| state.source_mode.set(SourceMode::Url), "VIDEO URL" }
            }
            if state.source_mode() == SourceMode::Local {
                button {
                    class: if compact { "dropzone compact" } else { "dropzone" },
                    disabled: state.running(),
                    onclick: move |_| choose_file(state.input),
                    span { class: "file-icon", if has_file { "✓" } else { "↥" } }
                    div { strong { "{input_name(state.input())}" }
                        small { if has_file { "Click to choose another file" } else { "Audio or video · stays local until you start" } }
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
                        small { "One public video · playlists and live streams are blocked" }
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
            div { span { "MODEL" } small { "Speed vs. accuracy" } }
            button { class: if state.model() == "large-v3-turbo" { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set("large-v3-turbo".to_owned()), "Turbo" }
            button { class: if state.model() == "large-v3" { "selected" } else { "" }, disabled: state.running(), onclick: move |_| state.model.set("large-v3".to_owned()), "Precise" }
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
            if state.running() { "JOB RUNNING…" } else if !state.colab_ready { "COLAB SIDECAR MISSING" } else if !source_tool_ready { "YT-DLP SIDECAR MISSING" } else { "START ON T4  →" }
        }
        if !state.colab_ready || !state.yt_dlp_ready || !state.deno_ready {
            p { class: "setup-hint", "Run scripts/package-sidecars.sh, or install the missing commands on PATH" }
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
                    span { "{index + 1}" } div { strong { "{stage.label()}" } small { "{pipeline_note(stage)}" } }
                    if stage == Stage::Transcribing {
                        if let Some(value) = estimate {
                            div { class: "time-estimate",
                                strong { "~{colab::format_time(value.processing_seconds)} estimated" }
                                small { "{colab::format_time(value.media_seconds)} media · selected model" }
                            }
                        } else {
                            div { class: "time-estimate pending", small { "Estimate appears after upload" } }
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
    let mut stage = ui.stage;
    let mut logs = ui.logs;
    let mut estimate = ui.estimate;
    let mut running = ui.running;
    stage.set(Stage::Queued);
    logs.set(vec![
        "Job accepted — preparing a disposable session".to_owned(),
    ]);
    estimate.set(None);
    running.set(true);
    thread::spawn(move || {
        colab::run_job(&request, |event| {
            let _ = sender.unbounded_send(event);
        });
    });
}

fn input_name(input: Option<PathBuf>) -> String {
    input.map_or_else(
        || "Choose a recording".to_owned(),
        |path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            )
        },
    )
}

const fn pipeline_note(stage: Stage) -> &'static str {
    match stage {
        Stage::DownloadingSource => "yt-dlp · skipped for local files",
        Stage::Allocating => "Fresh, named Colab session",
        Stage::Uploading => "Direct to /content — no Drive",
        Stage::Installing => "Ephemeral dependency install",
        Stage::Transcribing => "Spanish · FP16 · CUDA",
        Stage::Downloading => "Text beside the source file",
        Stage::CleaningUp => "Stop VM and billing",
        _ => "",
    }
}
