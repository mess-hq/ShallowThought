//! Ministry colors and the local artwork. No filesystem or network assets.

use std::sync::Arc;

use gpui_kit::{
    App, Div, FontWeight, Image, ImageFormat, Window, WindowAppearance,
    base::{ColorTokens, Theme, ThemeAppearance},
    div,
    prelude::*,
    px, rgb, rgba,
};

pub const SERIF: &str = if cfg!(target_os = "macos") {
    "Georgia"
} else {
    "DejaVu Serif"
};
pub const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};
pub const INKS: [u32; 5] = [0xc34511, 0xf67b22, 0xffbe55, 0x83834c, 0x205a4b];

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: u32,
    pub sidebar: u32,
    pub field: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub wash: u32,
    pub primary: u32,
    pub on_primary: u32,
    pub rule: u32,
    pub header: u32,
}

impl Palette {
    pub fn apply(window: &Window, cx: &mut App) -> Self {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );

        // Capture both appearances without changing the operator's desktop.
        #[cfg(all(feature = "native-test", debug_assertions))]
        let dark = match std::env::var("THO_TEST_APPEARANCE").as_deref() {
            Ok("dark") => true,
            Ok("light") => false,
            _ => dark,
        };

        let palette = if dark {
            Self {
                canvas: 0x33271f,
                sidebar: 0x2a201a,
                field: 0x281e17,
                ink: 0xfbeed7,
                muted: 0xd6bf9f,
                accent: 0xa3d6bf,
                wash: 0x293f35,
                primary: 0xff965b,
                on_primary: 0x301a10,
                rule: 0x705643,
                header: 0x271a13,
            }
        } else {
            Self {
                canvas: 0xfff9ed,
                sidebar: 0xf6ecd4,
                field: 0xfffefa,
                ink: 0x38261d,
                muted: 0x725b48,
                accent: 0x195645,
                wash: 0xe2eddb,
                primary: 0xb54112,
                on_primary: 0xfff9eb,
                rule: 0xe6c38c,
                header: 0x38261d,
            }
        };

        let theme = Theme::global_mut(cx);
        theme.appearance = if dark {
            ThemeAppearance::Dark
        } else {
            ThemeAppearance::Light
        };

        let mut colors = if dark {
            ColorTokens::dark()
        } else {
            ColorTokens::light()
        };

        colors.foreground = rgb(palette.ink).into();
        colors.muted_foreground = rgb(palette.muted).into();
        colors.surface = rgb(palette.field).into();
        colors.selection = rgba(if dark { 0x9bdcbd55 } else { 0x27856544 }).into();
        theme.tokens.colors = colors;
        palette
    }
}

pub struct Art {
    pub seal: Arc<Image>,
    pub hero: Arc<Image>,
    pub working: Arc<Image>,
    pub review: Arc<Image>,
}

impl Art {
    pub fn load() -> Self {
        let png = |bytes: &[u8]| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
        Self {
            seal: png(include_bytes!(
                "../../assets/brand/exports/MESS-sunburst.png"
            )),
            hero: png(include_bytes!("../assets/shallow-thought-hero.png")),
            working: png(include_bytes!(
                "../../assets/brand/exports/investigating.png"
            )),
            review: png(include_bytes!("../../assets/brand/exports/reviewing.png")),
        }
    }
}

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn heading(size: f32) -> Div {
    div()
        .font_family(SERIF)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .line_height(px(size * 1.16))
}

pub fn stripe(width: f32) -> Div {
    row()
        .flex_none()
        .children(INKS.map(|color| div().w(px(width)).h(px(10.)).bg(rgb(color))))
}

pub fn label(color: u32) -> Div {
    div()
        .font_family(MONO)
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(rgb(color))
}
