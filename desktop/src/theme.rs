//! Ministry colors and the local artwork. No filesystem or network assets.

use std::sync::Arc;

use gpui_kit::{
    App, Div, FontWeight, Image, ImageFormat, Window, WindowAppearance, WindowControlArea,
    base::{ColorTokens, Theme, ThemeAppearance},
    div, img,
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
    pub disabled: u32,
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
                disabled: 0x513e2f,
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
                disabled: 0xf2e4cd,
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

#[derive(Clone)]
pub struct Art {
    pub idle: Arc<Image>,
    pub seal: Arc<Image>,
    pub hero: Arc<Image>,
    pub working: Arc<Image>,
    pub review: Arc<Image>,
}

impl Art {
    pub fn load() -> Self {
        let png = |bytes: &[u8]| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()));
        Self {
            idle: png(include_bytes!("../../assets/brand/exports/idle.png")),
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

pub fn header(
    art: &Art,
    color: Palette,
    width: f32,
    section: Option<&'static str>,
    action: Div,
) -> Div {
    let compact = width < 460.;
    let title = row()
        .h_full()
        .flex_1()
        .min_w_0()
        .pl(px(if cfg!(target_os = "macos") { 102. } else { 24. }))
        .gap(px(11.))
        .window_control_area(WindowControlArea::Drag)
        .when(!compact, |d| d.child(img(art.seal.clone()).size(px(34.))))
        .child(
            heading(if compact {
                15.
            } else if width < 560. {
                19.
            } else {
                24.
            })
            .text_color(rgb(0xfff4dd))
            .child(if compact {
                section.unwrap_or("Shallow Thought")
            } else {
                "Shallow Thought"
            }),
        )
        .when_some(section.filter(|_| width >= 560.), |d, label| {
            d.child(
                div()
                    .ml(px(12.))
                    .pl(px(22.))
                    .border_l_1()
                    .border_color(rgb(0x92705a))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xefdabe))
                    .child(label),
            )
        });

    column()
        .flex_none()
        .w_full()
        .child(
            row()
                .bg(rgb(color.header))
                .w_full()
                .h(px(58.))
                .child(title)
                .child(action),
        )
        .children(
            [(0xbf4215, 2.), (0xffb74d, 3.), (0x205a4b, 3.)]
                .map(|(c, h)| div().h(px(h)).w_full().bg(rgb(c))),
        )
}

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn sliders(color: u32) -> Div {
    let ink = rgb(color);

    column()
        .flex_none()
        .w(px(20.))
        .children([5., 11., 3.].map(|left| {
            row()
                .h(px(6.))
                .child(div().w(px(left)).h(px(1.5)).bg(ink))
                .child(
                    div()
                        .size(px(5.))
                        .border_color(ink)
                        .border(px(1.5))
                        .rounded_full(),
                )
                .child(div().flex_1().h(px(1.5)).bg(ink))
        }))
}

pub fn lock(color: u32) -> Div {
    let outline = |w, h| {
        div()
            .w(px(w))
            .h(px(h))
            .border_color(rgb(color))
            .border(px(1.5))
    };

    column()
        .items_center()
        .flex_none()
        .child(outline(8., 7.).rounded_t(px(5.)).border_b_0())
        .child(
            outline(13., 10.)
                .rounded(px(2.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(1.5)).h(px(3.)).bg(rgb(color))),
        )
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
