#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod document;
mod i18n;
mod job;
mod setup;

use std::path::PathBuf;
use std::thread;

use base64::Engine as _;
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

const CSS: &str = include_str!("../assets/main.css");
const LOGO: &[u8] = include_bytes!("../logo.png");

fn main() -> std::process::ExitCode {
    match cli::run() {
        cli::Invocation::Exit(code) => code,
        cli::Invocation::Desktop => {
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
    transcript: Option<PathBuf>,
    open_error: Option<String>,
    cleanup_warning: Option<String>,
    cancelling: bool,
}

impl JobStatus {
    fn ready(language: Language) -> Self {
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

    fn begin(&mut self, language: Language) {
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

    fn apply(&mut self, event: JobEvent, language: Language) {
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

/// Every fixed transcription language, sorted by its name in the UI language.
fn language_options(language: Language) -> Vec<(TranscriptionLanguage, &'static str)> {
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
        Stage::Cancelled => text(language, "transcription-cancelled"),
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
