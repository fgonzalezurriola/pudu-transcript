#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "../../../src/cli.rs"]
mod cli;
// The Dioxus frontend's single-job status is shared but unused here.
#[allow(dead_code, reason = "Shared with the Dioxus frontend")]
#[path = "../../../src/desktop.rs"]
mod desktop;
#[path = "../../../src/document.rs"]
mod document;
#[path = "../../../src/i18n.rs"]
mod i18n;
#[path = "../../../src/job/mod.rs"]
mod job;
#[path = "../../../src/setup.rs"]
mod setup;

mod queue;
mod theme;
mod view;

use std::borrow::Cow;
use std::process::ExitCode;

use gpui::{
    AppContext as _, Application, AssetSource, Bounds, KeyBinding, SharedString, WindowBounds,
    WindowDecorations, WindowOptions, px, size,
};
use gpui_component::{Root, TitleBar};
use gpui_component_assets::Assets;

const DEVELOPMENT_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const TITLE: &str = "Pudu Transcript";

/// Lucide icons the app adds to GPUI Component's set, under `pudu/icons/`.
const ICONS: &[(&str, &[u8])] = &[
    ("upload", include_bytes!("../assets/icons/upload.svg")),
    ("music", include_bytes!("../assets/icons/music.svg")),
    ("film", include_bytes!("../assets/icons/film.svg")),
    ("link", include_bytes!("../assets/icons/link.svg")),
    (
        "list-video",
        include_bytes!("../assets/icons/list-video.svg"),
    ),
    ("lock", include_bytes!("../assets/icons/lock.svg")),
    (
        "rotate-ccw",
        include_bytes!("../assets/icons/rotate-ccw.svg"),
    ),
    (
        "skip-forward",
        include_bytes!("../assets/icons/skip-forward.svg"),
    ),
    ("clock", include_bytes!("../assets/icons/clock.svg")),
    ("file-text", include_bytes!("../assets/icons/file-text.svg")),
    ("zap", include_bytes!("../assets/icons/zap.svg")),
    ("target", include_bytes!("../assets/icons/target.svg")),
    ("plus", include_bytes!("../assets/icons/plus.svg")),
    ("x", include_bytes!("../assets/icons/x.svg")),
    (
        "folder-open",
        include_bytes!("../assets/icons/folder-open.svg"),
    ),
    (
        "circle-check",
        include_bytes!("../assets/icons/circle-check.svg"),
    ),
    ("circle-x", include_bytes!("../assets/icons/circle-x.svg")),
    (
        "circle-dashed",
        include_bytes!("../assets/icons/circle-dashed.svg"),
    ),
    (
        "triangle-alert",
        include_bytes!("../assets/icons/triangle-alert.svg"),
    ),
    (
        "chevron-down",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "chevron-right",
        include_bytes!("../assets/icons/chevron-right.svg"),
    ),
    ("globe", include_bytes!("../assets/icons/globe.svg")),
    ("trash", include_bytes!("../assets/icons/trash.svg")),
    ("copy", include_bytes!("../assets/icons/copy.svg")),
];

struct PuduAssets;

impl AssetSource for PuduAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "pudu/mark.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../../favicon.svg"))));
        }
        if let Some(name) = path
            .strip_prefix("pudu/icons/")
            .and_then(|name| name.strip_suffix(".svg"))
        {
            return Ok(ICONS
                .iter()
                .find(|(icon, _)| *icon == name)
                .map(|(_, bytes)| Cow::Borrowed(*bytes)));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Assets.list(path)
    }
}

fn main() -> ExitCode {
    match cli::run() {
        cli::Invocation::Exit(code) => code,
        cli::Invocation::Desktop(files) => {
            Application::new().with_assets(PuduAssets).run(move |cx| {
                gpui_component::init(cx);
                cx.bind_keys([
                    KeyBinding::new("secondary-o", view::ChooseFiles, Some("Pudu")),
                    KeyBinding::new("secondary-l", view::FocusLinks, Some("Pudu")),
                    KeyBinding::new("secondary-enter", view::Start, Some("Pudu")),
                    KeyBinding::new("secondary-v", view::Paste, Some("Pudu")),
                ]);
                cx.on_window_closed(|cx| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();

                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1040.), px(720.)),
                        cx,
                    ))),
                    window_min_size: Some(size(px(420.), px(520.))),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(TITLE.into()),
                        ..TitleBar::title_bar_options()
                    }),
                    window_decorations: Some(WindowDecorations::Client),
                    app_id: Some("pudu-transcript-gpui".to_owned()),
                    ..Default::default()
                };
                if let Err(error) = cx.open_window(options, |window, cx| {
                    window.set_window_title(TITLE);
                    theme::sync(window, cx);
                    let view = cx.new(|cx| view::Pudu::new(files, window, cx));
                    let weak = view.downgrade();
                    window.on_window_should_close(cx, move |_, cx| {
                        weak.update(cx, view::Pudu::request_close).unwrap_or(true)
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                }) {
                    eprintln!("{TITLE}: {error}");
                    cx.quit();
                }
            });
            ExitCode::SUCCESS
        }
    }
}
