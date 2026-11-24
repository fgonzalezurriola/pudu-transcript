use std::path::PathBuf;
use std::thread;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt as _;
use gpui::{
    Context, Div, Entity, FontWeight, ImageSource, Render, Resource, SharedString, Subscription,
    Window, div, img, prelude::*, px, relative, rgb,
};
use gpui_component::{
    Disableable, IndexPath, Sizable, StyledExt, TitleBar,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
    select::{SearchableVec, Select, SelectItem, SelectState},
};

use crate::desktop::{
    JobStatus, SourceMode, format_media, input_name, language_options, pick_media, pipeline_note,
    ui_stage_label,
};
use crate::i18n::{Language, text};
use crate::job::{
    self, Cancellation, Capabilities, JobRequest, JobSource, Stage, TranscriptionLanguage,
    WhisperModel,
};

const BACKGROUND: u32 = 0x0a0a0a;
const CARD: u32 = 0x151515;
const BORDER: u32 = 0x303030;
const TEXT: u32 = 0xe8e8e8;
const MUTED: u32 = 0xa5a5a5;
const ERROR: u32 = 0xf3a6a6;
const STAGES: [Stage; 7] = [
    Stage::DownloadingSource,
    Stage::Allocating,
    Stage::Uploading,
    Stage::Installing,
    Stage::Transcribing,
    Stage::Downloading,
    Stage::CleaningUp,
];

#[derive(Clone)]
struct SpokenLanguage(TranscriptionLanguage, &'static str);

impl SelectItem for SpokenLanguage {
    type Value = TranscriptionLanguage;

    fn title(&self) -> SharedString {
        self.1.into()
    }

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

fn spoken_languages(language: Language) -> Vec<SpokenLanguage> {
    std::iter::once(SpokenLanguage(
        TranscriptionLanguage::DETECT,
        text(language, "detect-language"),
    ))
    .chain(
        language_options(language)
            .into_iter()
            .map(|(code, name)| SpokenLanguage(code, name)),
    )
    .collect()
}

pub struct Pudu {
    language: Language,
    input: Option<PathBuf>,
    url: Entity<InputState>,
    spoken: Entity<SelectState<SearchableVec<SpokenLanguage>>>,
    source: SourceMode,
    model: WhisperModel,
    job: JobStatus,
    cancellation: Cancellation,
    capabilities: Capabilities,
    choosing_file: bool,
    close_when_done: bool,
    details_open: bool,
    settings_open: bool,
    setup_open: bool,
    setup_running: bool,
    setup_message: Option<Result<(), String>>,
    _url_observer: Subscription,
}

impl Pudu {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = Language::from_system();
        let url =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://youtube.com/watch?v=…"));
        let options = spoken_languages(language);
        let selected = options
            .iter()
            .position(|item| item.0 == TranscriptionLanguage::SPANISH);
        let spoken = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(options),
                selected.map(|row| IndexPath::default().row(row)),
                window,
                cx,
            )
            .searchable(true)
        });

        Self {
            language,
            input: None,
            _url_observer: cx.observe(&url, |_, _, cx| cx.notify()),
            url,
            spoken,
            source: SourceMode::Local,
            model: WhisperModel::LargeV3Turbo,
            job: JobStatus::ready(language),
            cancellation: Cancellation::default(),
            capabilities: job::capabilities(),
            choosing_file: false,
            close_when_done: false,
            details_open: false,
            settings_open: false,
            setup_open: false,
            setup_running: false,
            setup_message: None,
        }
    }

    fn text(&self, key: &'static str) -> &'static str {
        text(self.language, key)
    }

    fn set_language(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        self.language = language;
        self.settings_open = false;
        self.spoken.update(cx, |spoken, cx| {
            let selected = spoken
                .selected_value()
                .copied()
                .unwrap_or(TranscriptionLanguage::SPANISH);
            spoken.set_items(SearchableVec::new(spoken_languages(language)), window, cx);
            spoken.set_selected_value(&selected, window, cx);
        });
        cx.notify();
    }

    fn source(&self, cx: &Context<Self>) -> Option<JobSource> {
        match self.source {
            SourceMode::Local => self.input.clone().map(JobSource::Local),
            SourceMode::Url if self.capabilities.yt_dlp => {
                let url = self.url.read(cx).value();
                (url.starts_with("https://") || url.starts_with("http://"))
                    .then(|| JobSource::Url(url.to_string()))
            }
            SourceMode::Url => None,
        }
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing_file = true;
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        thread::spawn(move || {
            let _ = sender.send(pick_media());
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = receiver.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.choosing_file = false;
                if let Ok(Some(path)) = result {
                    view.input = Some(path);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source(cx) else {
            return;
        };
        if self.job.running || self.setup_running || !self.capabilities.colab {
            return;
        }
        let request = JobRequest {
            source,
            model: self.model,
            language: self
                .spoken
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(TranscriptionLanguage::SPANISH),
        };
        self.cancellation = Cancellation::default();
        let cancellation = self.cancellation.clone();
        self.job.begin(self.language);
        self.details_open = false;
        cx.notify();

        let (sender, mut receiver) = mpsc::unbounded();
        thread::spawn(move || {
            job::run(&request, &cancellation, |event| {
                let _ = sender.unbounded_send(event);
            });
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Some(event) = receiver.next().await {
                if view
                    .update_in(cx, |view, window, cx| {
                        view.job.apply(event, view.language);
                        if view.job.stage == Stage::Failed {
                            view.details_open = true;
                        }
                        if !view.job.running
                            && std::mem::take(&mut view.close_when_done)
                            && view.job.cleanup_warning.is_none()
                        {
                            window.remove_window();
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.cancellation.cancel();
        self.job.cancelling = true;
        cx.notify();
    }

    pub fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.job.running {
            return true;
        }
        self.close_when_done = true;
        self.cancel(cx);
        false
    }

    fn open_transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.job.transcript.clone() else {
            return;
        };
        self.job.open_error = None;
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        let opened_path = path.clone();
        thread::spawn(move || {
            let _ = sender.send(crate::document::open(&opened_path));
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Err(error)) = receiver.await {
                let _ = view.update_in(cx, |view, _, cx| {
                    if view.job.transcript.as_ref() == Some(&path) {
                        view.job.open_error = Some(error);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn run_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.setup_running = true;
        self.setup_message = None;
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        thread::spawn(move || {
            let result = crate::setup::run();
            let _ = sender.send((result, job::capabilities()));
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = receiver.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.setup_running = false;
                if let Ok((result, capabilities)) = result {
                    view.capabilities = capabilities;
                    view.setup_message = Some(result.and_then(|()| {
                        if capabilities.colab && capabilities.yt_dlp && capabilities.deno {
                            Ok(())
                        } else {
                            Err(view.text("windows-components-missing").to_owned())
                        }
                    }));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn form(&self, cx: &Context<Self>) -> Div {
        let busy = self.job.running;
        let can_start =
            !busy && !self.setup_running && self.capabilities.colab && self.source(cx).is_some();
        let source_ready = self.source == SourceMode::Local || self.capabilities.yt_dlp;
        let submit_label = if busy {
            "transcribing"
        } else if !self.capabilities.colab || !source_ready {
            "setup-required"
        } else {
            "start-transcription"
        };
        let source_tabs = [
            (SourceMode::Local, "local-file", true),
            (SourceMode::Url, "video-link", self.capabilities.yt_dlp),
        ];
        let qualities = [
            (WhisperModel::LargeV3Turbo, "faster"),
            (WhisperModel::LargeV3, "more-accurate"),
        ];

        card()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .children(source_tabs.map(|(mode, label, available)| {
                        Button::new(label)
                            .label(self.text(label))
                            .flex_1()
                            .when(mode == self.source, Button::primary)
                            .disabled(busy || !available)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.source = mode;
                                cx.notify();
                            }))
                    })),
            )
            .map(|form| match self.source {
                SourceMode::Local => form.child(
                    Button::new("media")
                        .h(px(78.))
                        .w_full()
                        .disabled(busy || self.choosing_file)
                        .child(
                            div()
                                .v_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(input_name(self.input.clone(), self.language)),
                                )
                                .child(muted(self.text(if self.input.is_some() {
                                    "choose-a-different-file"
                                } else {
                                    "select-audio-or-video-file"
                                }))),
                        )
                        .on_click(cx.listener(|view, _, window, cx| view.choose_file(window, cx))),
                ),
                SourceMode::Url => form.child(
                    div()
                        .v_flex()
                        .gap_2()
                        .child(Input::new(&self.url).large().disabled(busy))
                        .child(muted(self.text("paste-link-to-public-video"))),
                ),
            })
            .child(
                row_label(
                    self.text("spoken-language"),
                    self.text("choose-spoken-language"),
                )
                .child(
                    div()
                        .w(px(160.))
                        .flex_shrink_0()
                        .child(Select::new(&self.spoken).disabled(busy)),
                ),
            )
            .child(
                row_label(
                    self.text("transcription-quality"),
                    self.text("choose-faster-or-more-accurate"),
                )
                .child(div().h_flex().gap_1().children(qualities.map(
                    |(model, label)| {
                        Button::new(label)
                            .label(self.text(label))
                            .when(model == self.model, Button::primary)
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.model = model;
                                cx.notify();
                            }))
                    },
                ))),
            )
            .child(
                Button::new("start")
                    .w_full()
                    .large()
                    .primary()
                    .label(self.text(submit_label))
                    .disabled(!can_start)
                    .on_click(cx.listener(|view, _, window, cx| view.start_job(window, cx))),
            )
            .when(cfg!(windows), |form| {
                form.child(
                    Button::new("setup")
                        .label(self.text(if self.setup_running {
                            "windows-setup-running"
                        } else {
                            "windows-setup"
                        }))
                        .disabled(self.setup_running || busy)
                        .on_click(cx.listener(|view, _, window, cx| view.run_setup(window, cx))),
                )
                .child(muted(self.text("windows-setup-description")))
                .when_some(self.setup_message.as_ref(), |form, result| {
                    form.child(match result {
                        Ok(()) => muted(self.text("windows-setup-complete")),
                        Err(message) => {
                            alert(format!("{} {message}", self.text("windows-setup-failed")))
                        }
                    })
                })
            })
            .when(
                !(self.capabilities.colab && self.capabilities.yt_dlp && self.capabilities.deno),
                |form| {
                    form.child(muted(self.text("missing-components")))
                        .child(
                            Button::new("setup-details")
                                .label(self.text("technical-setup-details"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.setup_open = !view.setup_open;
                                    cx.notify();
                                })),
                        )
                        .when(self.setup_open, |form| {
                            form.child(muted(self.text(if cfg!(windows) {
                                "setup-instructions-windows"
                            } else {
                                "setup-instructions"
                            })))
                        })
                },
            )
    }

    fn status(&self, cx: &Context<Self>) -> Div {
        let stage = self.job.stage;
        let progress = stage.progress();
        card()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(ui_stage_label(self.language, stage)),
                    )
                    .child(muted(format!("{progress}% {}", self.text("complete")))),
            )
            .child(
                div().h(px(5.)).rounded_full().bg(rgb(BORDER)).child(
                    div()
                        .h_full()
                        .rounded_full()
                        .bg(rgb(TEXT))
                        .w(relative(f32::from(progress) / 100.)),
                ),
            )
            .when(self.job.running, |card| {
                card.child(
                    Button::new("cancel")
                        .label(self.text(if self.job.cancelling {
                            "cancelling"
                        } else {
                            "cancel-transcription"
                        }))
                        .disabled(self.job.cancelling || stage == Stage::CleaningUp)
                        .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                )
            })
            .when_some(self.job.cleanup_warning.as_ref(), |card, warning| {
                card.child(alert(warning.clone()))
            })
            .when_some(self.job.transcript.as_ref(), |card, path| {
                card.child(muted(path.display().to_string())).child(
                    Button::new("open-transcript")
                        .primary()
                        .label(self.text("open-transcript"))
                        .on_click(
                            cx.listener(|view, _, window, cx| view.open_transcript(window, cx)),
                        ),
                )
            })
            .when_some(self.job.open_error.as_ref(), |card, error| {
                card.child(alert(format!(
                    "{} {error}",
                    self.text("open-transcript-failed")
                )))
            })
            .when_some(self.job.error.as_ref(), |card, error| {
                card.child(alert(error.clone()))
            })
            .child(
                Button::new("details")
                    .label(self.text("advanced-details"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.details_open = !view.details_open;
                        cx.notify();
                    })),
            )
            .when(self.details_open, |card| card.child(self.details()))
    }

    fn details(&self) -> Div {
        div()
            .v_flex()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.text("progress-details")),
            )
            .children(STAGES.into_iter().map(|stage| {
                let label = ui_stage_label(self.language, stage);
                div()
                    .v_flex()
                    .child(
                        div()
                            .text_sm()
                            .when(stage.progress() <= self.job.stage.progress(), |label| {
                                label.font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(label),
                    )
                    .child(muted(pipeline_note(self.language, stage)))
                    .when(stage == Stage::Transcribing, |step| {
                        let estimate = self.job.estimate.map_or_else(
                            || self.text("estimate-after-upload").to_owned(),
                            |value| {
                                format!(
                                    "~{} {} {}",
                                    job::format_time(value.processing_seconds),
                                    self.text("estimated"),
                                    format_media(self.language, value.media_seconds)
                                )
                            },
                        );
                        step.child(muted(estimate))
                    })
            }))
            .child(
                div()
                    .mt_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.text("activity-log")),
            )
            .children(
                self.job
                    .logs
                    .iter()
                    .rev()
                    .take(8)
                    .rev()
                    .map(|line| muted(line.clone())),
            )
    }
}

impl Render for Pudu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .child(
                TitleBar::new()
                    .child(div().text_sm().child(crate::TITLE))
                    .on_close_window(cx.listener(|view, _, window, cx| {
                        if view.request_close(cx) {
                            window.remove_window();
                        }
                    })),
            )
            .child(
                div()
                    .id("pudu-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .v_flex()
                            .items_center()
                            .p_6()
                            .pb_12()
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .justify_end()
                                    .gap_2()
                                    .when(self.settings_open, |bar| {
                                        bar.children(
                                            [
                                                (Language::English, "english"),
                                                (Language::Spanish, "spanish"),
                                            ]
                                            .map(
                                                |(language, label)| {
                                                    Button::new(label)
                                                        .label(self.text(label))
                                                        .when(
                                                            self.language == language,
                                                            Button::primary,
                                                        )
                                                        .on_click(cx.listener(
                                                            move |view, _, window, cx| {
                                                                view.set_language(
                                                                    language, window, cx,
                                                                )
                                                            },
                                                        ))
                                                },
                                            ),
                                        )
                                    })
                                    .child(
                                        Button::new("settings")
                                            .label(self.text("settings"))
                                            .ghost()
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.settings_open = !view.settings_open;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .w_full()
                                    .max_w(px(568.))
                                    .gap_5()
                                    .child(
                                        div()
                                            .v_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                img(ImageSource::Resource(Resource::Embedded(
                                                    "logo.png".into(),
                                                )))
                                                .size(px(114.)),
                                            )
                                            .child(
                                                div()
                                                    .text_3xl()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(self.text("app-title")),
                                            )
                                            .child(muted(self.text("app-subtitle"))),
                                    )
                                    .child(self.form(cx))
                                    .when(
                                        self.job.running || self.job.stage != Stage::Queued,
                                        |page| page.child(self.status(cx)),
                                    )
                                    .child(
                                        div()
                                            .v_flex()
                                            .gap_1()
                                            .px_3()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(self.text("privacy-notice")),
                                            )
                                            .child(muted(self.text("privacy-description"))),
                                    ),
                            ),
                    ),
            )
    }
}

fn card() -> Div {
    div()
        .v_flex()
        .gap_3()
        .p_4()
        .rounded_xl()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(CARD))
}

fn muted(label: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(label.into())
}

fn alert(label: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(rgb(ERROR))
        .p_2()
        .child(label.into())
}

fn row_label(title: &'static str, note: &'static str) -> Div {
    div().h_flex().justify_between().gap_3().child(
        div()
            .v_flex()
            .min_w_0()
            .child(div().text_sm().child(title))
            .child(muted(note)),
    )
}
