//! The desktop window. GPUI element trees are long builder chains, so the
//! render functions exceed Clippy's line limit.
#![allow(clippy::too_many_lines)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt as _;
use gpui::{
    AnyElement, ClipboardItem, Context, Div, DragMoveEvent, ElementId, Entity, ExternalPaths,
    FocusHandle, FontWeight, HighlightStyle, Hsla, MouseButton, SharedString, StyledText,
    Subscription, Window, actions, div, prelude::*, px, relative,
};
use gpui_component::{
    Disableable, Icon, IconNamed, IndexPath, Sizable, StyledExt, TitleBar,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    select::{SearchableVec, Select, SelectItem, SelectState},
    spinner::Spinner,
};

use crate::desktop::{language_options, pick_media_files, ui_stage_label};
use crate::i18n::{Language, text};
use crate::job::{
    self, Cancellation, Capabilities, PLAYLIST_LIMIT, QueueEvent, Stage, TranscriptionLanguage,
    WhisperModel,
};
use crate::queue::{Item, ItemId, Media, Queue, State, file_name, links_in};
use crate::theme::{self, Palette};

actions!(pudu, [ChooseFiles, FocusLinks, Start, Paste]);

/// Below this width the two panels stack.
const WIDE_LAYOUT: f32 = 860.;
const RESOLVERS: usize = 4;
const ACTIVITY_LINES: usize = 60;
const SHORTCUT: &str = if cfg!(target_os = "macos") {
    "⌘↩"
} else {
    "Ctrl+Enter"
};

#[derive(Clone, Copy)]
pub enum Glyph {
    Upload,
    Music,
    Film,
    Link,
    ListVideo,
    Lock,
    Retry,
    Skip,
    Clock,
    FileText,
    Zap,
    Target,
    Plus,
    Close,
    FolderOpen,
    CircleCheck,
    CircleX,
    CircleDashed,
    Alert,
    ChevronDown,
    ChevronRight,
    Globe,
    Trash,
    Copy,
}

impl IconNamed for Glyph {
    fn path(self) -> SharedString {
        let name = match self {
            Self::Upload => "upload",
            Self::Music => "music",
            Self::Film => "film",
            Self::Link => "link",
            Self::ListVideo => "list-video",
            Self::Lock => "lock",
            Self::Retry => "rotate-ccw",
            Self::Skip => "skip-forward",
            Self::Clock => "clock",
            Self::FileText => "file-text",
            Self::Zap => "zap",
            Self::Target => "target",
            Self::Plus => "plus",
            Self::Close => "x",
            Self::FolderOpen => "folder-open",
            Self::CircleCheck => "circle-check",
            Self::CircleX => "circle-x",
            Self::CircleDashed => "circle-dashed",
            Self::Alert => "triangle-alert",
            Self::ChevronDown => "chevron-down",
            Self::ChevronRight => "chevron-right",
            Self::Globe => "globe",
            Self::Trash => "trash",
            Self::Copy => "copy",
        };
        format!("pudu/icons/{name}.svg").into()
    }
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Links,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent view toggles, not a state machine"
)]
pub struct Pudu {
    language: Language,
    tab: Tab,
    links: Entity<InputState>,
    spoken: Entity<SelectState<SearchableVec<SpokenLanguage>>>,
    model: WhisperModel,
    queue: Queue,
    capabilities: Capabilities,
    focus: FocusHandle,
    choosing_files: bool,
    close_when_done: bool,
    drop_hover: bool,
    expanded: HashSet<ItemId>,
    hovered: Option<ItemId>,
    activity_open: bool,
    notice: Option<String>,
    setup_open: bool,
    setup_running: bool,
    setup_message: Option<Result<(), String>>,
    window_title: String,
    _subscriptions: Vec<Subscription>,
}

impl Pudu {
    pub fn new(files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let language = Language::from_system();
        let links = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(text(language, "q-links-placeholder"))
        });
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
        let subscriptions = vec![
            cx.subscribe_in(&links, window, |view, _, event, window, cx| match event {
                InputEvent::PressEnter { secondary: true } => view.add_links(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe_window_appearance(window, |_, window, cx| theme::sync(window, cx)),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut queue = Queue::default();
        queue.add_files(files);
        Self {
            language,
            tab: Tab::Files,
            links,
            spoken,
            model: WhisperModel::LargeV3Turbo,
            queue,
            capabilities: job::capabilities(),
            focus,
            choosing_files: false,
            close_when_done: false,
            drop_hover: false,
            expanded: HashSet::new(),
            hovered: None,
            activity_open: false,
            notice: None,
            setup_open: false,
            setup_running: false,
            setup_message: None,
            window_title: crate::TITLE.to_owned(),
            _subscriptions: subscriptions,
        }
    }

    fn t(&self, key: &'static str) -> &'static str {
        text(self.language, key)
    }

    fn set_language(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        if self.language == language {
            return;
        }
        self.language = language;
        self.spoken.update(cx, |spoken, cx| {
            let selected = spoken
                .selected_value()
                .copied()
                .unwrap_or(TranscriptionLanguage::SPANISH);
            spoken.set_items(SearchableVec::new(spoken_languages(language)), window, cx);
            spoken.set_selected_value(&selected, window, cx);
        });
        self.links.update(cx, |links, cx| {
            links.set_placeholder(text(language, "q-links-placeholder"), window, cx);
        });
        self.notice = None;
        cx.notify();
    }

    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.notice = None;
        if tab == Tab::Links {
            self.links.update(cx, |links, cx| links.focus(window, cx));
        }
        cx.notify();
    }

    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let added = self.queue.add_files(paths);
        self.notice = None;
        if added > 0 {
            self.tab = Tab::Files;
        }
        cx.notify();
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.choosing_files {
            return;
        }
        self.choosing_files = true;
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        let title = self.t("q-choose-files").trim_end_matches('…').to_owned();
        thread::spawn(move || {
            let _ = sender.send(pick_media_files(&title));
        });
        cx.spawn_in(window, async move |view, cx| {
            let files = receiver.await.unwrap_or_default();
            let _ = view.update_in(cx, |view, _, cx| {
                view.choosing_files = false;
                view.add_files(files, cx);
            });
        })
        .detach();
    }

    /// Queue the links typed in the links box, or start when it is empty.
    fn add_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.links.read(cx).value().to_string();
        if typed.trim().is_empty() {
            self.start(window, cx);
            return;
        }
        if !self.capabilities.yt_dlp {
            self.notice = Some(self.t("q-links-unavailable").to_owned());
            cx.notify();
            return;
        }
        let (links, ignored) = links_in(&typed);
        let jobs: Vec<_> = links
            .into_iter()
            .filter_map(|url| self.queue.add_link(&url).map(|id| (id, url, false)))
            .collect();
        self.notice = (ignored > 0).then(|| self.t("q-ignored-text").to_owned());
        if jobs.is_empty() && ignored > 0 {
            cx.notify();
            return;
        }
        self.links
            .update(cx, |links, cx| links.set_value("", window, cx));
        Self::resolve(jobs, window, cx);
        cx.notify();
    }

    /// Queue the links and files on the clipboard, outside the links box.
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let files: Vec<PathBuf> = clipboard
            .lines()
            .map(str::trim)
            .map(|line| line.strip_prefix("file://").map_or(line, |path| path))
            .map(|line| PathBuf::from(percent_decode(line)))
            .filter(|path| path.is_absolute() && path.exists())
            .collect();
        if !files.is_empty() {
            self.add_files(files, cx);
            return;
        }
        if links_in(&clipboard).0.is_empty() {
            return;
        }
        self.tab = Tab::Links;
        self.links.update(cx, |links, cx| {
            links.set_value(clipboard.trim().to_owned(), window, cx);
        });
        self.add_links(window, cx);
    }

    /// Read link metadata on a few background threads.
    fn resolve(jobs: Vec<(ItemId, String, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        if jobs.is_empty() {
            return;
        }
        let workers = jobs.len().min(RESOLVERS);
        let pending = Arc::new(Mutex::new(jobs.into_iter()));
        let (sender, mut receiver) = mpsc::unbounded();
        for _ in 0..workers {
            let pending = Arc::clone(&pending);
            let sender = sender.clone();
            thread::spawn(move || {
                loop {
                    let next = pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .next();
                    let Some((id, url, whole)) = next else {
                        break;
                    };
                    let result = job::resolve_link(&url, whole, &Cancellation::default());
                    if sender.unbounded_send((id, result)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        cx.spawn_in(window, async move |view, cx| {
            while let Some((id, result)) = receiver.next().await {
                let truncated = result
                    .as_ref()
                    .ok()
                    .and_then(|link| link.playlist.as_ref())
                    .is_some_and(|playlist| playlist.total > PLAYLIST_LIMIT);
                let updated = view.update_in(cx, |view, window, cx| {
                    let added = view.queue.resolve(id, result);
                    let checks: Vec<_> = added
                        .into_iter()
                        .filter_map(|id| view.queue.check(id).map(|url| (id, url, false)))
                        .collect();
                    Self::resolve(checks, window, cx);
                    if truncated {
                        view.notice = Some(fill(
                            view.t("q-playlist-limit"),
                            &[("limit", &PLAYLIST_LIMIT.to_string())],
                        ));
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn expand_playlist(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(url) = self.queue.expand_playlist(id) {
            Self::resolve(vec![(id, url, true)], window, cx);
            cx.notify();
        }
    }

    fn spoken_language(&self, cx: &Context<Self>) -> TranscriptionLanguage {
        self.spoken
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or(TranscriptionLanguage::SPANISH)
    }

    /// Why the queue cannot start, if it cannot.
    fn start_blocker(&self) -> Option<&'static str> {
        if self.queue.is_running() {
            return Some("transcribing");
        }
        if self.queue.ready().next().is_none() {
            return Some(if self.queue.is_resolving() {
                "q-start-hint-resolving"
            } else {
                "q-start-hint-empty"
            });
        }
        if !self.capabilities.colab || self.setup_running {
            return Some("q-start-hint-setup");
        }
        if !self.capabilities.yt_dlp && self.queue.ready().any(|item| item.media.is_link()) {
            return Some("q-start-hint-links");
        }
        if self.queue.is_resolving() {
            return Some("q-start-hint-resolving");
        }
        None
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.start_blocker().is_some() {
            return;
        }
        let language = self.spoken_language(cx);
        let Some((request, cancellation)) = self.queue.start(self.model, language) else {
            return;
        };
        self.expanded.clear();
        self.notice = None;
        cx.notify();
        let (sender, mut receiver) = mpsc::unbounded();
        thread::spawn(move || {
            job::run_queue(&request, &cancellation, |event| {
                let _ = sender.unbounded_send(event);
            });
        });
        cx.spawn_in(window, async move |view, cx| {
            while let Some(event) = receiver.next().await {
                let finished = matches!(event, QueueEvent::Finished);
                let updated = view.update_in(cx, |view, window, cx| {
                    view.queue.apply(event);
                    if finished
                        && std::mem::take(&mut view.close_when_done)
                        && view.queue.runtime_warning.is_none()
                    {
                        window.remove_window();
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.queue.cancel();
        cx.notify();
    }

    pub fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.queue.is_running() {
            return true;
        }
        self.close_when_done = true;
        self.cancel(cx);
        false
    }

    fn open(&mut self, id: ItemId, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(State::Done(path)) = self.queue.item(id).map(|item| item.state.clone()) else {
            return;
        };
        self.queue.set_open_error(id, None);
        cx.notify();
        let (sender, receiver) = oneshot::channel();
        thread::spawn(move || {
            let _ = sender.send(if reveal {
                crate::document::reveal(&path)
            } else {
                crate::document::open(&path)
            });
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Err(error)) = receiver.await {
                let _ = view.update_in(cx, |view, _, cx| {
                    view.queue.set_open_error(id, Some(error));
                    cx.notify();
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
                            Err(view.t("windows-components-missing").to_owned())
                        }
                    }));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Pudu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::get(cx);
        let wide = window.viewport_size().width >= px(WIDE_LAYOUT);
        // Show the queue's progress in the taskbar while it runs.
        let title = match self
            .queue
            .summary(self.model.processing_factor())
            .filter(|_| self.queue.is_running())
        {
            Some(summary) => format!(
                "{}/{} · {}",
                summary.done + summary.failed + summary.skipped,
                summary.total,
                crate::TITLE
            ),
            None => crate::TITLE.to_owned(),
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        let body = if wide {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .gap_5()
                .p_5()
                .child(
                    div()
                        .v_flex()
                        .w(px(388.))
                        .flex_shrink_0()
                        .min_h_0()
                        .child(self.compose(cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(self.queue_panel(true, cx)),
                )
                .into_any_element()
        } else {
            div()
                .id("narrow")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .v_flex()
                        .gap_4()
                        .p_4()
                        .child(self.compose(cx))
                        .child(self.queue_panel(false, cx)),
                )
                .into_any_element()
        };
        div()
            .id("pudu")
            .track_focus(&self.focus)
            .key_context("Pudu")
            .on_action(cx.listener(|view, _: &ChooseFiles, window, cx| {
                view.choose_files(window, cx);
            }))
            .on_action(cx.listener(|view, _: &FocusLinks, window, cx| {
                view.set_tab(Tab::Links, window, cx);
            }))
            .on_action(cx.listener(|view, _: &Start, window, cx| view.start(window, cx)))
            .on_action(cx.listener(|view, _: &Paste, window, cx| view.paste(window, cx)))
            .on_drop(cx.listener(|view, paths: &ExternalPaths, _, cx| {
                view.add_files(paths.paths().to_vec(), cx);
            }))
            .v_flex()
            .size_full()
            .bg(palette.background)
            .text_color(palette.text)
            .child(self.title_bar(cx))
            .child(body)
            .child(self.footer(cx))
    }
}

impl Pudu {
    fn title_bar(&self, cx: &mut Context<Self>) -> TitleBar {
        let palette = Palette::get(cx);
        TitleBar::new()
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .child(mark().size(px(20.)).text_color(palette.accent))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::TITLE),
                    ),
            )
            .child(
                div()
                    .id("interface-language")
                    .mr_2()
                    .h_flex()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(palette.border)
                    // Keep clicks here from moving the window.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .pl_1p5()
                            .pr_0p5()
                            .child(icon(Glyph::Globe).size_3p5().text_color(palette.muted)),
                    )
                    .children([(Language::English, "EN"), (Language::Spanish, "ES")].map(
                        |(language, label)| {
                            let selected = self.language == language;
                            div()
                                .id(label)
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .map(|pill| {
                                    if selected {
                                        pill.bg(palette.raised).text_color(palette.text)
                                    } else {
                                        pill.text_color(palette.muted)
                                            .hover(|style| style.text_color(palette.text))
                                    }
                                })
                                .child(label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.set_language(language, window, cx);
                                }))
                        },
                    )),
            )
            .on_close_window(cx.listener(|view, _, window, cx| {
                if view.request_close(cx) {
                    window.remove_window();
                }
            }))
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let label = self.t("privacy-notice");
        let notice = format!("{label}  {}", self.t("privacy-description"));
        div()
            .flex_shrink_0()
            .h_flex()
            .items_start()
            .gap_2()
            .px_5()
            .py_2p5()
            .border_t_1()
            .border_color(palette.border)
            .text_xs()
            .text_color(palette.muted)
            .child(icon(Glyph::Lock).size_3p5().mt(px(1.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(StyledText::new(notice).with_highlights([(
                        0..label.len(),
                        HighlightStyle {
                            color: Some(palette.text),
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..HighlightStyle::default()
                        },
                    )])),
            )
    }

    fn compose(&self, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let running = self.queue.is_running();
        let blocker = self.start_blocker();
        let ready = self.queue.ready().count();
        let start_label = match (running, ready) {
            (true, _) => self.t("transcribing").to_owned(),
            (false, 0) => self.t("start-transcription").to_owned(),
            (false, 1) => self.t("q-start-one").to_owned(),
            (false, count) => fill(self.t("q-start-many"), &[("count", &count.to_string())]),
        };
        let missing =
            !(self.capabilities.colab && self.capabilities.yt_dlp && self.capabilities.deno);

        // On a short window the fields scroll and the start button stays
        // in view at the bottom of the card.
        let fields = div()
            .id("compose-fields")
            .v_flex()
            .gap_3()
            .flex_shrink()
            .min_h_0()
            .overflow_y_scroll()
            .child(heading(self.t("q-add-media")))
            .child(self.tabs(cx))
            .child(match self.tab {
                Tab::Files => self.dropzone(cx),
                Tab::Links => self.links_box(cx),
            })
            .when_some(self.notice.clone(), |fields, notice| {
                fields.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(palette.warning)
                        .child(icon(Glyph::Alert).size_3p5())
                        .child(notice),
                )
            })
            .child(div().my_1().h(px(1.)).bg(palette.border))
            .child(self.options(running, cx));
        card(palette)
            .gap_3()
            .p_4()
            .min_h_0()
            .child(fields)
            .child(
                div()
                    .v_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        Button::new("start")
                            .large()
                            .primary()
                            .w_full()
                            .label(start_label)
                            .loading(running)
                            .disabled(blocker.is_some())
                            .tooltip(SHORTCUT)
                            .on_click(cx.listener(|view, _, window, cx| view.start(window, cx))),
                    )
                    .when_some(blocker.filter(|_| !running), |section, key| {
                        section.child(
                            div()
                                .text_xs()
                                .text_center()
                                .text_color(palette.muted)
                                .child(self.t(key)),
                        )
                    }),
            )
            .when(missing || cfg!(windows), |card| card.child(self.setup(cx)))
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        div()
            .h_flex()
            .p_1()
            .gap_1()
            .rounded_lg()
            .bg(palette.raised)
            .children(
                [
                    (Tab::Files, "q-files", Glyph::Upload),
                    (Tab::Links, "q-links", Glyph::Link),
                ]
                .map(|(tab, key, glyph)| {
                    let selected = self.tab == tab;
                    div()
                        .id(key)
                        .flex_1()
                        .h_flex()
                        .justify_center()
                        .gap_2()
                        .h(px(32.))
                        .rounded_md()
                        .text_sm()
                        .cursor_pointer()
                        .map(|tab| {
                            if selected {
                                tab.bg(palette.surface)
                                    .shadow_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(palette.text)
                            } else {
                                tab.text_color(palette.muted)
                                    .hover(|style| style.text_color(palette.text))
                            }
                        })
                        .child(icon(glyph).size_4())
                        .child(self.t(key))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.set_tab(tab, window, cx);
                        }))
                }),
            )
    }

    fn dropzone(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = Palette::get(cx);
        div()
            .id("dropzone")
            .v_flex()
            .items_center()
            .gap_2()
            .px_4()
            .py_4()
            .rounded_lg()
            .border_1()
            .border_dashed()
            .border_color(palette.strong_border)
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(palette.accent).bg(palette.accent_soft)
            })
            // GPUI 0.2.2 redraws drag-over styles only after a frame painted
            // during a drag, and nothing repaints when files enter from
            // another app. Repaint when the pointer crosses the drop zone.
            .on_drag_move(
                cx.listener(|view, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let over = event.bounds.contains(&event.event.position);
                    if view.drop_hover != over {
                        view.drop_hover = over;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .size(px(40.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(palette.accent_soft)
                    .child(icon(Glyph::Upload).size_5().text_color(palette.accent)),
            )
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_center()
                    .child(self.t("q-drop-files")),
            )
            .child(
                div()
                    .text_xs()
                    .text_center()
                    .text_color(palette.muted)
                    .child(self.t("q-drop-files-hint")),
            )
            .child(
                Button::new("choose-files")
                    .outline()
                    .small()
                    .mt_1()
                    .icon(Icon::new(Glyph::Plus))
                    .label(self.t(if self.choosing_files {
                        "q-choosing-files"
                    } else {
                        "q-choose-files"
                    }))
                    .disabled(self.choosing_files)
                    .tooltip(if cfg!(target_os = "macos") {
                        "⌘O"
                    } else {
                        "Ctrl+O"
                    })
                    .on_click(cx.listener(|view, _, window, cx| view.choose_files(window, cx))),
            )
            .into_any_element()
    }

    fn links_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = Palette::get(cx);
        let empty = self.links.read(cx).value().trim().is_empty();
        div()
            .v_flex()
            .gap_2()
            .child(Input::new(&self.links))
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(palette.muted)
                            .child(if self.capabilities.yt_dlp {
                                fill(self.t("q-add-links-hint"), &[("shortcut", SHORTCUT)])
                            } else {
                                self.t("q-links-unavailable").to_owned()
                            }),
                    )
                    .child(
                        Button::new("add-links")
                            .small()
                            .primary()
                            .icon(Icon::new(Glyph::Plus))
                            .label(self.t("q-add-links"))
                            .disabled(empty || !self.capabilities.yt_dlp)
                            .on_click(
                                cx.listener(|view, _, window, cx| view.add_links(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn options(&self, running: bool, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let qualities = [
            (
                WhisperModel::LargeV3Turbo,
                "faster",
                "q-faster-hint",
                Glyph::Zap,
            ),
            (
                WhisperModel::LargeV3,
                "more-accurate",
                "q-accurate-hint",
                Glyph::Target,
            ),
        ];
        div()
            .v_flex()
            .gap_2()
            .child(field(
                self.t("q-spoken-language"),
                self.t("q-spoken-language-hint"),
                palette,
            ))
            .child(Select::new(&self.spoken).disabled(running))
            .child(div().mt_2().child(field(self.t("q-quality"), "", palette)))
            .child(div().flex().flex_row().gap_2().children(qualities.map(
                |(model, title, hint, glyph)| {
                    let selected = self.model == model;
                    div()
                        .id(title)
                        .flex_1()
                        .min_w_0()
                        .v_flex()
                        .gap_0p5()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .map(|option| {
                            if selected {
                                option.border_color(palette.accent).bg(palette.accent_soft)
                            } else {
                                option.border_color(palette.border)
                            }
                        })
                        .when(running, |option| option.opacity(0.6))
                        .when(!running, |option| {
                            option
                                .cursor_pointer()
                                .when(!selected, |option| {
                                    option.hover(|style| style.border_color(palette.strong_border))
                                })
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.model = model;
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .h_flex()
                                .gap_2()
                                .child(icon(glyph).size_4().text_color(if selected {
                                    palette.accent
                                } else {
                                    palette.muted
                                }))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(self.t(title)),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette.muted)
                                .child(self.t(hint)),
                        )
                },
            )))
    }

    fn setup(&self, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let missing =
            !(self.capabilities.colab && self.capabilities.yt_dlp && self.capabilities.deno);
        div()
            .v_flex()
            .gap_2()
            .p_3()
            .rounded_lg()
            .when(missing, |box_| box_.bg(palette.danger_soft))
            .when(missing, |box_| {
                box_.child(
                    div()
                        .h_flex()
                        .gap_2()
                        .text_sm()
                        .text_color(palette.danger)
                        .child(icon(Glyph::Alert).size_4())
                        .child(self.t("missing-components")),
                )
                .child(
                    Button::new("setup-details")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(if self.setup_open {
                            Glyph::ChevronDown
                        } else {
                            Glyph::ChevronRight
                        }))
                        .label(self.t("technical-setup-details"))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.setup_open = !view.setup_open;
                            cx.notify();
                        })),
                )
                .when(self.setup_open, |box_| {
                    box_.child(div().text_xs().text_color(palette.muted).child(self.t(
                        if cfg!(windows) {
                            "setup-instructions-windows"
                        } else {
                            "setup-instructions"
                        },
                    )))
                })
            })
            .when(cfg!(windows), |box_| {
                box_.child(
                    Button::new("setup")
                        .small()
                        .label(self.t(if self.setup_running {
                            "windows-setup-running"
                        } else {
                            "windows-setup"
                        }))
                        .disabled(self.setup_running || self.queue.is_running())
                        .on_click(cx.listener(|view, _, window, cx| view.run_setup(window, cx))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.muted)
                        .child(self.t("windows-setup-description")),
                )
                .when_some(self.setup_message.as_ref(), |box_, result| {
                    box_.child(div().text_xs().child(match result {
                        Ok(()) => self.t("windows-setup-complete").to_owned(),
                        Err(message) => format!("{} {message}", self.t("windows-setup-failed")),
                    }))
                })
            })
    }

    fn queue_panel(&self, wide: bool, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let items = self.queue.items();
        let running = self.queue.is_running();
        let list = div()
            .v_flex()
            .children(items.iter().map(|item| self.row(item, cx)));
        card(palette)
            .when(wide, |card| card.flex_1().min_h_0())
            .when(!wide, |card| card.min_h(px(320.)))
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .gap_3()
                    .px_5()
                    .pt_4()
                    .pb_3()
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(heading(self.t("q-queue")))
                            .when(!items.is_empty(), |title| {
                                title.child(
                                    div()
                                        .px_2()
                                        .rounded_full()
                                        .bg(palette.raised)
                                        .text_xs()
                                        .text_color(palette.muted)
                                        .child(items.len().to_string()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .when(running, |actions| {
                                actions.child(
                                    Button::new("cancel-all")
                                        .small()
                                        .outline()
                                        .label(self.t(if self.queue.is_cancelling() {
                                            "cancelling"
                                        } else {
                                            "q-cancel-all"
                                        }))
                                        .disabled(
                                            self.queue.is_cancelling() || self.queue.is_releasing(),
                                        )
                                        .tooltip(self.t("q-cancel-confirm"))
                                        .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                                )
                            })
                            .when(!running && self.queue.has_failed_items(), |actions| {
                                actions.child(
                                    Button::new("retry-failed")
                                        .small()
                                        .ghost()
                                        .icon(Icon::new(Glyph::Retry))
                                        .label(self.t("q-retry-failed"))
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.queue.retry_failed();
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(!running && self.queue.has_finished_items(), |actions| {
                                actions.child(
                                    Button::new("clear-finished")
                                        .small()
                                        .ghost()
                                        .icon(Icon::new(Glyph::Trash))
                                        .label(self.t("q-clear-finished"))
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.queue.clear_finished();
                                            view.expanded.clear();
                                            cx.notify();
                                        })),
                                )
                            }),
                    ),
            )
            .when_some(self.summary(cx), Div::child)
            .child(div().h(px(1.)).bg(palette.border))
            .map(|card| {
                if items.is_empty() {
                    card.child(self.empty_state(cx))
                } else if wide {
                    card.child(
                        div()
                            .id("queue-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(list),
                    )
                } else {
                    card.child(list)
                }
            })
            .when(!self.queue.activity.is_empty(), |card| {
                card.child(self.activity(cx))
            })
    }

    fn summary(&self, cx: &Context<Self>) -> Option<Div> {
        let palette = Palette::get(cx);
        let summary = self.queue.summary(self.model.processing_factor())?;
        let running = self.queue.is_running();
        let headline = if self.queue.is_cancelling() {
            self.t("cancelling").to_owned()
        } else if self.queue.is_releasing() {
            self.t("q-releasing").to_owned()
        } else if let Some(item) = self.queue.active() {
            let State::Working(stage) = item.state else {
                unreachable!("an active item is working")
            };
            format!(
                "{} · {}",
                ui_stage_label(self.language, stage),
                item.title()
            )
        } else if running {
            self.queue
                .items()
                .iter()
                .find_map(|item| match item.state {
                    State::Working(stage) => Some(ui_stage_label(self.language, stage)),
                    _ => None,
                })
                .unwrap_or_else(|| self.t("getting-ready"))
                .to_owned()
        } else {
            fill(
                self.t("q-summary-finished"),
                &[
                    ("done", &summary.done.to_string()),
                    ("total", &summary.total.to_string()),
                ],
            )
        };
        let mut details = Vec::new();
        // While cancelling, skipped items would count as done.
        if running && !self.queue.is_cancelling() {
            details.push(fill(
                self.t("q-summary-running"),
                &[
                    (
                        "done",
                        &(summary.done + summary.failed + summary.skipped).to_string(),
                    ),
                    ("total", &summary.total.to_string()),
                ],
            ));
            if let Some(seconds) = summary.remaining_seconds.filter(|seconds| *seconds >= 1.) {
                details.push(fill(
                    self.t("q-time-left"),
                    &[("time", &job::format_time(seconds))],
                ));
            }
        } else {
            if summary.failed > 0 {
                details.push(fill(
                    self.t("q-summary-failed"),
                    &[("count", &summary.failed.to_string())],
                ));
            }
            if summary.skipped > 0 {
                details.push(fill(
                    self.t("q-summary-skipped"),
                    &[("count", &summary.skipped.to_string())],
                ));
            }
        }
        let all_done = !running && summary.done == summary.total;
        let status = if running {
            Spinner::new()
                .small()
                .color(palette.accent)
                .into_any_element()
        } else if all_done {
            icon(Glyph::CircleCheck)
                .size_4()
                .text_color(palette.success)
                .into_any_element()
        } else {
            icon(Glyph::Alert)
                .size_4()
                .text_color(palette.warning)
                .into_any_element()
        };
        Some(
            div()
                .v_flex()
                .gap_2()
                .px_5()
                .pb_4()
                .child(
                    div()
                        .h_flex()
                        .justify_between()
                        .gap_3()
                        .child(
                            div().h_flex().gap_2().min_w_0().child(status).child(
                                one_line(div().min_w_0())
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(headline),
                            ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(palette.muted)
                                .child(details.join(" · ")),
                        ),
                )
                .child(bar(
                    summary.progress,
                    if running {
                        palette.accent
                    } else if all_done {
                        palette.success
                    } else {
                        palette.warning
                    },
                    palette,
                ))
                .when(running && summary.total > 1, |block| {
                    block.child(
                        div()
                            .text_xs()
                            .text_color(palette.subtle)
                            .child(self.t("q-runtime-shared")),
                    )
                })
                .when_some(self.queue.runtime_warning.clone(), |block, warning| {
                    block.child(alert(warning, self.t("q-release-unconfirmed"), palette))
                }),
        )
    }

    fn empty_state(&self, cx: &Context<Self>) -> Div {
        let palette = Palette::get(cx);
        let steps = [
            "q-step-upload",
            "q-step-transcribe",
            "q-step-save",
            "q-step-clean",
        ];
        div()
            .flex_1()
            .v_flex()
            .items_center()
            .justify_center()
            .gap_4()
            .px_8()
            .py_6()
            .child(
                div()
                    .size(px(72.))
                    .rounded(px(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(palette.accent_soft)
                    .child(mark().size(px(48.)).text_color(palette.accent)),
            )
            .child(
                div()
                    .v_flex()
                    .items_center()
                    .gap_1()
                    .max_w(px(420.))
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t("q-empty-title")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_center()
                            .text_color(palette.muted)
                            .child(self.t("q-empty-body")),
                    ),
            )
            .child(div().v_flex().gap_2().max_w(px(420.)).w_full().children(
                steps.iter().enumerate().map(|(index, key)| {
                    div()
                        .h_flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .size(px(20.))
                                .flex_shrink_0()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(palette.raised)
                                .text_xs()
                                .text_color(palette.muted)
                                .child((index + 1).to_string()),
                        )
                        .child(div().text_sm().text_color(palette.muted).child(self.t(key)))
                }),
            ))
    }

    fn row(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let palette = Palette::get(cx);
        let id = item.id;
        let expanded = self.expanded.contains(&id);
        let active = self.queue.active().is_some_and(|active| active.id == id);
        let glyph = match &item.media {
            Media::File(path) if is_video(path) => Glyph::Film,
            Media::File(_) => Glyph::Music,
            Media::Link {
                playlist: Some(_), ..
            } => Glyph::ListVideo,
            Media::Link { .. } => Glyph::Link,
        };
        let (status_icon, status_text, status_color) = self.status(item, palette);
        let error = match &item.state {
            State::Failed(error) | State::Unresolved(error) => {
                Some(without_command(error).to_owned())
            }
            _ => item.open_error.clone(),
        };
        let (actions, secondary) = self.row_actions(item, expanded, cx);
        let subtitle = self.subtitle(item);

        div()
            .id(ElementId::from(("item", id)))
            .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                if *hovered {
                    view.hovered = Some(id);
                } else if view.hovered == Some(id) {
                    view.hovered = None;
                }
                cx.notify();
            }))
            .v_flex()
            .gap_2()
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(palette.border)
            .map(|row| {
                if active {
                    row.bg(palette.accent_soft)
                } else {
                    row.hover(|style| style.bg(palette.background))
                }
            })
            .child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(
                        div()
                            .size(px(34.))
                            .flex_shrink_0()
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(palette.raised)
                            .child(icon(glyph).size_4().text_color(palette.muted)),
                    )
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                one_line(div())
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(item.title()),
                            )
                            .child(
                                one_line(div())
                                    .text_xs()
                                    .text_color(palette.muted)
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .gap_1p5()
                            .text_xs()
                            .text_color(status_color)
                            .child(status_icon)
                            .child(status_text),
                    )
                    .child(div().h_flex().flex_shrink_0().gap_0p5().children(actions))
                    .child(
                        div()
                            .h_flex()
                            .flex_shrink_0()
                            .gap_0p5()
                            // Shown only on hover, so titles keep the width.
                            .when(expanded || self.hovered == Some(id), |actions| {
                                actions.children(secondary)
                            }),
                    ),
            )
            .when_some(self.progress(item, palette), |row, progress| {
                row.child(progress)
            })
            .when_some(error, |row, error| {
                row.child(
                    div()
                        .pl(px(46.))
                        .text_xs()
                        .text_color(palette.danger)
                        .when(!expanded, |error| error.line_clamp(3))
                        .child(error),
                )
            })
            .when_some(item.warning.clone(), |row, warning| {
                row.child(div().pl(px(46.)).child(alert(
                    warning,
                    self.t("q-release-unconfirmed"),
                    palette,
                )))
            })
            .when(expanded, |row| {
                row.child(
                    div()
                        .ml(px(46.))
                        .v_flex()
                        .gap_0p5()
                        .p_2()
                        .rounded_md()
                        .bg(palette.background)
                        .font_family("monospace")
                        .text_xs()
                        .text_color(palette.muted)
                        .children(
                            item.logs
                                .iter()
                                .rev()
                                .take(12)
                                .rev()
                                .map(|line| div().child(line.clone())),
                        ),
                )
            })
            .into_any_element()
    }

    /// The stage bar and time left of a working item.
    fn progress(&self, item: &Item, palette: Palette) -> Option<Div> {
        let State::Working(stage) = item.state else {
            return None;
        };
        let estimate = item
            .estimate
            .filter(|_| stage == Stage::Transcribing)
            .map(|estimate| {
                fill(
                    self.t("q-time-left"),
                    &[("time", &job::format_time(estimate.processing_seconds))],
                )
            });
        Some(
            div()
                .pl(px(46.))
                .v_flex()
                .gap_1()
                .child(bar(
                    f32::from(stage.progress()) / 100.,
                    palette.accent,
                    palette,
                ))
                .when_some(estimate, |progress, estimate| {
                    progress.child(div().text_xs().text_color(palette.muted).child(estimate))
                }),
        )
    }

    fn subtitle(&self, item: &Item) -> String {
        match (&item.state, &item.media) {
            (State::Done(path), _) => fill(self.t("q-saved-as"), &[("name", &file_name(path))]),
            (_, Media::File(path)) => path.parent().map(home_relative).unwrap_or_default(),
            (
                _,
                Media::Link {
                    url,
                    duration,
                    playlist,
                    ..
                },
            ) => [Some(host(url)), duration.map(clock), playlist.clone()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
        }
    }

    /// The row's main actions, and those shown on hover.
    fn row_actions(
        &self,
        item: &Item,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let id = item.id;
        let running = self.queue.is_running();
        let mut actions: Vec<AnyElement> = Vec::new();
        let mut secondary: Vec<AnyElement> = Vec::new();
        let button = |name: &'static str| Button::new(ElementId::from((name, id)));
        match &item.state {
            State::Done(_) => {
                actions.push(
                    button("open")
                        .small()
                        .outline()
                        .icon(Icon::new(Glyph::FileText))
                        .label(self.t("q-open"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open(id, false, window, cx);
                        }))
                        .into_any_element(),
                );
                secondary.push(
                    button("reveal")
                        .small()
                        .ghost()
                        .icon(Icon::new(Glyph::FolderOpen))
                        .tooltip(self.t("q-show-in-folder"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open(id, true, window, cx);
                        }))
                        .into_any_element(),
                );
            }
            State::Failed(_) | State::Skipped if !running || !self.in_run(id) => {
                actions.push(
                    button("retry")
                        .small()
                        .ghost()
                        .icon(Icon::new(Glyph::Retry))
                        .tooltip(self.t("q-retry"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.queue.retry(id);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            State::Ready if item.in_playlist => {
                actions.push(
                    button("playlist")
                        .small()
                        .ghost()
                        .icon(Icon::new(Glyph::ListVideo))
                        .label(self.t("q-add-playlist"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.expand_playlist(id, window, cx);
                        }))
                        .into_any_element(),
                );
            }
            State::Waiting | State::Working(_) => {
                actions.push(
                    button("skip")
                        .small()
                        .ghost()
                        .icon(Icon::new(Glyph::Skip))
                        .tooltip(self.t("q-skip"))
                        .disabled(self.queue.is_cancelling() || self.queue.is_releasing())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.queue.skip(id);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            _ => {}
        }
        if !item.logs.is_empty() {
            secondary.push(
                button("details")
                    .small()
                    .ghost()
                    .icon(Icon::new(if expanded {
                        Glyph::ChevronDown
                    } else {
                        Glyph::ChevronRight
                    }))
                    .tooltip(self.t("q-details"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if !view.expanded.remove(&id) {
                            view.expanded.insert(id);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if !self.in_run(id) && item.state != State::Resolving {
            secondary.push(
                button("remove")
                    .small()
                    .ghost()
                    .icon(Icon::new(Glyph::Close))
                    .tooltip(self.t("q-remove"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.queue.remove(id);
                        view.expanded.remove(&id);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        (actions, secondary)
    }

    fn in_run(&self, id: ItemId) -> bool {
        self.queue.is_running()
            && self.queue.item(id).is_some_and(|item| {
                !matches!(
                    item.state,
                    State::Ready | State::Resolving | State::Unresolved(_)
                )
            })
    }

    fn status(&self, item: &Item, palette: Palette) -> (AnyElement, String, Hsla) {
        let spinner = || {
            Spinner::new()
                .xsmall()
                .color(palette.accent)
                .into_any_element()
        };
        let glyph =
            |glyph: Glyph, color: Hsla| icon(glyph).size_3p5().text_color(color).into_any_element();
        match &item.state {
            State::Resolving => (
                spinner(),
                self.t("q-state-resolving").to_owned(),
                palette.muted,
            ),
            State::Unresolved(_) => (
                glyph(Glyph::CircleX, palette.danger),
                self.t("q-state-unresolved").to_owned(),
                palette.danger,
            ),
            State::Ready => (
                glyph(Glyph::CircleDashed, palette.subtle),
                self.t("q-state-ready").to_owned(),
                palette.muted,
            ),
            State::Waiting => (
                glyph(Glyph::Clock, palette.subtle),
                self.t("q-state-waiting").to_owned(),
                palette.muted,
            ),
            State::Working(stage) => (
                spinner(),
                ui_stage_label(self.language, *stage).to_owned(),
                palette.text,
            ),
            State::Skipping => (
                spinner(),
                self.t("q-state-skipping").to_owned(),
                palette.muted,
            ),
            State::Done(_) => (
                glyph(Glyph::CircleCheck, palette.success),
                self.t("q-state-done").to_owned(),
                palette.success,
            ),
            State::Failed(_) => (
                glyph(Glyph::CircleX, palette.danger),
                self.t("q-state-failed").to_owned(),
                palette.danger,
            ),
            State::Skipped => (
                glyph(Glyph::Skip, palette.subtle),
                self.t("q-state-skipped").to_owned(),
                palette.muted,
            ),
        }
    }

    fn activity(&self, cx: &mut Context<Self>) -> Div {
        let palette = Palette::get(cx);
        div()
            .v_flex()
            .border_t_1()
            .border_color(palette.border)
            .child(
                div()
                    .id("activity-toggle")
                    .h_flex()
                    .gap_1()
                    .px_5()
                    .py_2()
                    .text_xs()
                    .text_color(palette.muted)
                    .cursor_pointer()
                    .hover(|style| style.text_color(palette.text))
                    .child(
                        icon(if self.activity_open {
                            Glyph::ChevronDown
                        } else {
                            Glyph::ChevronRight
                        })
                        .size_3p5(),
                    )
                    .child(self.t("activity-log"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.activity_open = !view.activity_open;
                        cx.notify();
                    })),
            )
            .when(self.activity_open, |log| {
                log.child(
                    div()
                        .id("activity")
                        .max_h(px(150.))
                        .overflow_y_scroll()
                        .mx_5()
                        .mb_3()
                        .p_2()
                        .rounded_md()
                        .bg(palette.background)
                        .font_family("monospace")
                        .text_xs()
                        .text_color(palette.muted)
                        .children(
                            self.queue
                                .activity
                                .iter()
                                .rev()
                                .take(ACTIVITY_LINES)
                                .map(|line| div().child(line.clone())),
                        ),
                )
            })
    }
}

/// One line that ends in "…" when it does not fit. GPUI 0.2.2 keeps the first
/// measurement of unwrapped text, so `truncate()` shows a clipped full line in
/// flex rows. A one-line clamp is measured again once the width is known.
fn one_line(element: Div) -> Div {
    element.overflow_hidden().text_ellipsis().line_clamp(1)
}

fn icon(glyph: Glyph) -> Icon {
    Icon::new(glyph)
}

/// The pudu mascot, drawn in the text color like an icon.
fn mark() -> Icon {
    Icon::empty().path("pudu/mark.svg")
}

fn card(palette: Palette) -> Div {
    div()
        .v_flex()
        .rounded_xl()
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .overflow_hidden()
}

fn heading(label: &'static str) -> Div {
    div()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

fn field(title: &'static str, hint: &'static str, palette: Palette) -> Div {
    div()
        .v_flex()
        .gap_0p5()
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
        .when(!hint.is_empty(), |field| {
            field.child(div().text_xs().text_color(palette.muted).child(hint))
        })
}

fn bar(progress: f32, color: Hsla, palette: Palette) -> Div {
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(palette.raised)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(color)
                .w(relative(progress.clamp(0., 1.))),
        )
}

/// A cleanup warning. When it names a command to run, show `lead` in the
/// interface language and the command with a copy button; the full message
/// stays in the activity log and the item's details.
fn alert(message: String, lead: &'static str, palette: Palette) -> Div {
    let command = command_in(&message).map(str::to_owned);
    let body = match &command {
        Some(command) => div()
            .v_flex()
            .gap_1()
            .child(lead)
            .child(div().text_color(palette.text).child(command.clone())),
        None => div().child(message),
    };
    div()
        .h_flex()
        .items_start()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(palette.danger_soft)
        .text_xs()
        .text_color(palette.danger)
        .child(icon(Glyph::Alert).size_3p5().mt(px(1.)))
        .child(body.flex_1().min_w_0())
        .when_some(command, |alert, command| {
            alert.child(
                Button::new(SharedString::from(format!("copy-{command}")))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(Glyph::Copy))
                    .tooltip(command.clone())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                    }),
            )
        })
}

/// The detail of a "`command` failed (code): detail" error. The full error
/// stays in the item's details.
fn without_command(error: &str) -> &str {
    if error.starts_with('`')
        && error.contains("` failed (")
        && let Some((_, detail)) = error.split_once("): ")
    {
        detail
    } else {
        error
    }
}

/// The command a warning asks the person to run.
fn command_in(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once("Run `")?;
    rest.split_once('`').map(|(command, _)| command)
}

/// Decode `%XX` escapes, as in the `file://` URIs file managers copy.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Replace `{ $name }` placeholders in a catalog message.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |message, (name, value)| {
            message.replace(&format!("{{ ${name} }}"), value)
        })
}

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["mp4", "m4v", "mkv", "mov", "webm", "avi", "mpeg"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

fn home_relative(path: &Path) -> String {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .map_or_else(
            || path.display().to_string(),
            |relative| {
                if relative.as_os_str().is_empty() {
                    "~".to_owned()
                } else {
                    format!("~/{}", relative.display())
                }
            },
        )
}

fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

fn clock(seconds: f64) -> String {
    let total = std::time::Duration::try_from_secs_f64(seconds.round())
        .map_or(0, |duration| duration.as_secs());
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_labels_are_formatted() {
        assert_eq!(
            fill("{ $done } of { $total }", &[("done", "2"), ("total", "5")]),
            "2 of 5"
        );
        assert_eq!(host("https://www.youtube.com/watch?v=1"), "youtube.com");
        assert_eq!(host("http://example.test"), "example.test");
        assert_eq!(clock(61.4), "1:01");
        assert_eq!(clock(3_725.), "1:02:05");
        assert_eq!(
            without_command("`colab upload -s a b c` failed (1): [colab] Upload failed"),
            "[colab] Upload failed"
        );
        assert_eq!(without_command("Unsupported URL"), "Unsupported URL");
        assert_eq!(
            percent_decode("/m/clase%204%20-%20f%C3%ADsica.mp3"),
            "/m/clase 4 - física.mp3"
        );
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(
            command_in("Cleanup warning: x. Run `colab stop -s a` if the session still exists."),
            Some("colab stop -s a")
        );
    }

    #[test]
    fn every_queue_message_exists_in_both_catalogs() {
        let catalogs = [
            include_str!("../assets/i18n/en-US.ftl"),
            include_str!("../assets/i18n/es-ES.ftl"),
        ];
        let source = include_str!("view.rs");
        let keys: Vec<_> = source
            .split('"')
            .filter(|word| {
                word.len() > 2
                    && word.starts_with("q-")
                    && word.chars().all(|ch| ch.is_ascii_lowercase() || ch == '-')
            })
            .collect();
        assert!(keys.len() > 30);
        for key in keys {
            for catalog in catalogs {
                assert!(
                    catalog
                        .lines()
                        .any(|line| line.starts_with(&format!("{key} = "))),
                    "{key} is missing"
                );
            }
        }
    }
}
