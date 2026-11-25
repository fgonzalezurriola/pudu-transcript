#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod desktop;
mod document;
mod i18n;
mod job;
mod setup;

use std::path::PathBuf;
use std::thread;

use base64::Engine as _;
use desktop::{
    JobStatus, SourceMode, format_media, input_name, language_options, pipeline_note,
    ui_stage_label,
};
use dioxus::desktop::tao::event::{Event, WindowEvent};
use dioxus::desktop::{
    Config, WindowBuilder, WindowCloseBehaviour, use_window, use_wry_event_handler,
};
use dioxus::prelude::*;
use futures_util::StreamExt as _;
use i18n::{Language, text};
use job::{
    JobEvent, JobRequest, JobSource, Stage, TimeEstimate, TranscriptionLanguage, WhisperModel,
};

const DEVELOPMENT_ROOT: &str = env!("CARGO_MANIFEST_DIR");
const CSS: &str = include_str!("../assets/main.css");
const LOGO: &[u8] = include_bytes!("../logo.png");

fn main() -> std::process::ExitCode {
    match cli::run() {
        cli::Invocation::Exit(code) => code,
        cli::Invocation::Desktop(files) => {
            if !files.is_empty() {
                eprintln!("This build opens one file at a time. Choose it in the window.");
            }
            launch_desktop();
            std::process::ExitCode::SUCCESS
        }
    }
}

fn launch_desktop() {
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

#[derive(Clone, PartialEq)]
struct UiState {
    language: Signal<Language>,
    input: Signal<Option<PathBuf>>,
    url: Signal<String>,
    source_mode: Signal<SourceMode>,
    model: Signal<WhisperModel>,
    transcription_language: Signal<TranscriptionLanguage>,
    job: Signal<JobStatus>,
    events: Coroutine<JobEvent>,
    capabilities: Signal<job::Capabilities>,
    setup_running: Signal<bool>,
    cancellation: Signal<job::Cancellation>,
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
    let cancellation = use_signal(job::Cancellation::default);
    let mut close_when_done = use_signal(|| false);
    let window = use_window();
    let close_window = window.clone();
    use_wry_event_handler(move |event, _| {
        if matches!(event, Event::WindowEvent { event: WindowEvent::CloseRequested, window_id, .. } if *window_id == close_window.id())
        {
            if job.peek().running {
                cancellation.peek().cancel();
                job.write().cancelling = true;
                close_when_done.set(true);
                close_window.set_close_behavior(WindowCloseBehaviour::WindowHides);
            } else {
                close_window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
            }
        }
    });
    let input = use_signal(|| None::<PathBuf>);
    let url = use_signal(String::new);
    let source_mode = use_signal(|| SourceMode::Local);
    let model = use_signal(|| WhisperModel::LargeV3Turbo);
    let transcription_language = use_signal(|| TranscriptionLanguage::SPANISH);
    let capabilities = use_signal(job::capabilities);
    let setup_running = use_signal(|| false);
    let logo = use_hook(|| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(LOGO)
        )
    });
    let events = use_coroutine(move |mut receiver: UnboundedReceiver<JobEvent>| {
        let window = window.clone();
        async move {
            while let Some(event) = receiver.next().await {
                let terminal = matches!(event, JobEvent::Finished(_) | JobEvent::Cancelled);
                job.write().apply(event, language());
                if terminal && close_when_done() {
                    close_when_done.set(false);
                    if job.peek().cleanup_warning.is_some() {
                        window.window.set_visible(true);
                    } else {
                        window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
                        window.close();
                    }
                }
            }
        }
    });

    let mut state = UiState {
        language,
        input,
        url,
        source_mode,
        model,
        transcription_language,
        job,
        events,
        capabilities,
        setup_running,
        cancellation,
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
                    LanguagePicker { state: state.clone() }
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

                        if state.running() {
                            button {
                                class: "setup-button",
                                disabled: state.job.read().cancelling || state.stage() == Stage::CleaningUp,
                                onclick: move |_| {
                                    state.cancellation.read().cancel();
                                    state.job.write().cancelling = true;
                                },
                                if state.job.read().cancelling { {state.text("cancelling")} }
                                else { {state.text("cancel-transcription")} }
                            }
                        }
                        if let Some(warning) = (state.job)().cleanup_warning {
                            div { class: "job-error", role: "alert", p { "{warning}" } }
                        }
                        if let Some(path) = (state.job)().transcript {
                            p { class: "transcript-path", "{path.display()}" }
                            button {
                                class: "start-button open-transcript",
                                onclick: move |_| open_transcript(state.job, path.clone()),
                                {state.text("open-transcript")}
                            }
                        }
                        if let Some(error) = (state.job)().open_error {
                            div { class: "job-error", role: "alert",
                                p { {state.text("open-transcript-failed")} " {error}" }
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
                button { class: if state.source_mode() == SourceMode::Url { "selected" } else { "" }, disabled: state.running() || !state.capabilities.read().yt_dlp, onclick: move |_| state.source_mode.set(SourceMode::Url), {state.text("video-link")} }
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
fn LanguagePicker(state: UiState) -> Element {
    let current = (state.transcription_language)();
    let label = state.text("spoken-language");
    rsx! {
        div { class: "model-picker language-picker",
            div { span { {label} } small { {state.text("choose-spoken-language")} } }
            select {
                aria_label: label,
                disabled: state.running(),
                onchange: move |event| {
                    if let Some(language) = TranscriptionLanguage::from_identifier(&event.value()) {
                        state.transcription_language.set(language);
                    }
                },
                option {
                    value: TranscriptionLanguage::DETECT.identifier(),
                    selected: current == TranscriptionLanguage::DETECT,
                    {state.text("detect-language")}
                }
                for (language, name) in language_options(state.language()) {
                    option {
                        key: "{language.identifier()}",
                        value: language.identifier(),
                        selected: current == language,
                        "{name}"
                    }
                }
            }
        }
    }
}

#[component]
fn StartButton(state: UiState) -> Element {
    let source_tool_ready =
        state.source_mode() == SourceMode::Local || state.capabilities.read().yt_dlp;
    let can_start = state.source_is_ready()
        && !state.running()
        && !(state.setup_running)()
        && state.capabilities.read().colab
        && source_tool_ready;
    rsx! {
        button {
            class: "start-button",
            disabled: !can_start,
            onclick: move |_| start_job(&state),
            if state.running() { {state.text("transcribing")} } else if !state.capabilities.read().colab || !source_tool_ready { {state.text("setup-required")} } else { {state.text("start-transcription")} }
        }
        if cfg!(windows) {
            WindowsSetup { state: state.clone() }
        }
        if !state.capabilities.read().colab || !state.capabilities.read().yt_dlp || !state.capabilities.read().deno {
            p { class: "setup-hint", {state.text("missing-components")} }
            details { class: "setup-details",
                summary { {state.text("technical-setup-details")} }
                p { {state.text(if cfg!(windows) { "setup-instructions-windows" } else { "setup-instructions" })} }
            }
        }
    }
}

#[component]
fn WindowsSetup(mut state: UiState) -> Element {
    let mut running = state.setup_running;
    let mut error = use_signal(|| None::<String>);
    let mut complete = use_signal(|| false);
    rsx! {
        button {
            class: "setup-button",
            disabled: running() || state.running(),
            onclick: move |_| {
                running.set(true);
                error.set(None);
                complete.set(false);
                let (sender, receiver) = futures_channel::oneshot::channel();
                thread::spawn(move || {
                    let result = setup::run();
                    let capabilities = job::capabilities();
                    let _ = sender.send((result, capabilities));
                });
                let language = state.language;
                spawn(async move {
                    if let Ok((result, capabilities)) = receiver.await {
                        state.capabilities.set(capabilities);
                        match result {
                            Ok(()) if capabilities.colab && capabilities.yt_dlp && capabilities.deno => complete.set(true),
                            Ok(()) => error.set(Some(text(language(), "windows-components-missing").to_owned())),
                            Err(message) => error.set(Some(message)),
                        }
                    }
                    running.set(false);
                });
            },
            if running() { {state.text("windows-setup-running")} }
            else { {state.text("windows-setup")} }
        }
        p { class: "setup-hint", {state.text("windows-setup-description")} }
        if complete() {
            p { role: "status", {state.text("windows-setup-complete")} }
        }
        if let Some(message) = error() {
            p { class: "job-error", role: "alert", {state.text("windows-setup-failed")} " {message}" }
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

fn open_transcript(mut status: Signal<JobStatus>, path: PathBuf) {
    status.write().open_error = None;
    let (sender, receiver) = futures_channel::oneshot::channel();
    let opened_path = path.clone();
    thread::spawn(move || {
        let _ = sender.send(document::open(&opened_path));
    });
    spawn(async move {
        if let Ok(Err(error)) = receiver.await {
            // An older document's result must not affect a new job.
            if status.read().transcript.as_ref() == Some(&path) {
                status.write().open_error = Some(error);
            }
        }
    });
}

fn choose_file(mut input: Signal<Option<PathBuf>>) {
    if let Some(path) = desktop::pick_media() {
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
        language: (ui.transcription_language)(),
    };
    let sender = ui.events.tx();
    let mut job = ui.job;
    let mut cancellation = ui.cancellation;
    cancellation.set(job::Cancellation::default());
    let cancellation = cancellation();
    job.write().begin(ui.language());
    thread::spawn(move || {
        job::run(&request, &cancellation, |event| {
            let _ = sender.unbounded_send(event);
        });
    });
}
