//! Pudu's colors in light and dark mode, applied over GPUI Component's theme.

use gpui::{App, Global, Hsla, Rgba, Window, WindowAppearance, rgb, rgba};
use gpui_component::{Theme, ThemeMode};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub background: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub border: Hsla,
    pub strong_border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub accent_soft: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub warning: Hsla,
}

impl Global for Palette {}

fn color(value: u32) -> Hsla {
    rgb(value).into()
}

fn alpha(value: u32) -> Hsla {
    let color: Rgba = rgba(value);
    color.into()
}

const DARK: fn() -> Palette = || Palette {
    background: color(0x0f_0f_10),
    surface: color(0x17_17_19),
    raised: color(0x1f_1f_22),
    border: color(0x2a_2a_2e),
    strong_border: color(0x3a_3a_40),
    text: color(0xec_ea_e6),
    muted: color(0xa3_a0_9a),
    subtle: color(0x72_70_6b),
    accent: color(0xf2_a6_5a),
    accent_hover: color(0xf6_b7_76),
    accent_text: color(0x24_15_06),
    accent_soft: alpha(0xf2_a6_5a_1f),
    success: color(0x7c_d4_9a),
    danger: color(0xf2_8b_82),
    danger_soft: alpha(0xf2_8b_82_1c),
    warning: color(0xf0_c4_6a),
};

const LIGHT: fn() -> Palette = || Palette {
    background: color(0xf6_f4_f1),
    surface: color(0xff_ff_ff),
    raised: color(0xf1_ee_ea),
    border: color(0xe3_df_d9),
    strong_border: color(0xcf_ca_c2),
    text: color(0x1d_1b_18),
    muted: color(0x6a_66_5f),
    subtle: color(0x95_90_88),
    accent: color(0xc2_5e_12),
    accent_hover: color(0xa9_51_0e),
    accent_text: color(0xff_ff_ff),
    accent_soft: alpha(0xc2_5e_12_17),
    success: color(0x1f_8a_4c),
    danger: color(0xc0_39_2b),
    danger_soft: alpha(0xc0_39_2b_14),
    warning: color(0x9a_6a_00),
};

impl Palette {
    pub fn get(cx: &App) -> Self {
        *cx.global::<Self>()
    }
}

/// Follow the window's light or dark appearance, unless
/// `PUDU_TRANSCRIPT_THEME` is `light` or `dark`.
pub fn sync(window: &mut Window, cx: &mut App) {
    let dark = match std::env::var("PUDU_TRANSCRIPT_THEME").as_deref() {
        Ok("light") => false,
        Ok("dark") => true,
        _ => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    apply(dark, Some(window), cx);
}

fn apply(dark: bool, window: Option<&mut Window>, cx: &mut App) {
    let palette = if dark { DARK() } else { LIGHT() };
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let theme = Theme::global_mut(cx);
    let colors = &mut theme.colors;
    colors.background = palette.background;
    colors.foreground = palette.text;
    colors.border = palette.border;
    colors.input = palette.strong_border;
    colors.ring = palette.accent;
    colors.caret = palette.accent;
    colors.selection = palette.accent_soft;
    colors.primary = palette.accent;
    colors.primary_hover = palette.accent_hover;
    colors.primary_active = palette.accent_hover;
    colors.primary_foreground = palette.accent_text;
    colors.secondary = palette.raised;
    colors.secondary_hover = palette.strong_border;
    colors.secondary_active = palette.strong_border;
    colors.secondary_foreground = palette.text;
    colors.muted = palette.raised;
    colors.muted_foreground = palette.muted;
    colors.accent = palette.raised;
    colors.accent_foreground = palette.text;
    colors.popover = palette.surface;
    colors.popover_foreground = palette.text;
    colors.list_active = palette.accent_soft;
    colors.list_active_border = palette.accent;
    colors.list_hover = palette.raised;
    colors.title_bar = palette.background;
    colors.title_bar_border = palette.border;
    colors.progress_bar = palette.accent;
    colors.tab_bar_segmented = palette.raised;
    colors.success = palette.success;
    colors.danger = palette.danger;
    colors.warning = palette.warning;
    colors.drop_target = palette.accent_soft;
    colors.drag_border = palette.accent;
    colors.window_border = palette.border;
    theme.radius = gpui::px(8.);
    theme.radius_lg = gpui::px(12.);
    cx.set_global(palette);
    if let Some(window) = window {
        window.refresh();
    }
}
