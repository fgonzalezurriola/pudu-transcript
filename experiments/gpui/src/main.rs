#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "../../../src/cli.rs"]
mod cli;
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

mod view;

use std::borrow::Cow;
use std::process::ExitCode;

use gpui::{
    AppContext as _, Application, AssetSource, Bounds, SharedString, WindowBounds,
    WindowDecorations, WindowOptions, px, size,
};
use gpui_component::{Root, Theme, ThemeMode, TitleBar};
use gpui_component_assets::Assets;

const DEVELOPMENT_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const TITLE: &str = "Pudu Transcript";

struct PuduAssets;

impl AssetSource for PuduAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "logo.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../../logo.png"))));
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
        cli::Invocation::Desktop => {
            Application::new().with_assets(PuduAssets).run(|cx| {
                gpui_component::init(cx);
                cx.on_window_closed(|cx| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();

                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1100.), px(780.)),
                        cx,
                    ))),
                    window_min_size: Some(size(px(640.), px(600.))),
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
                    Theme::change(ThemeMode::Dark, Some(window), cx);
                    let view = cx.new(|cx| view::Pudu::new(window, cx));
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
