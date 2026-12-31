//! The owner re-enters this exact binary. Dispatch it before GPUI can
//! initialize AppKit, Wayland or X11, even when no display is available.

mod model;
mod theme;
mod window;

use std::process::ExitCode;

use gpui_kit::{
    App, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px,
    size,
};
use shallowthought::experiment::desktop;

use model::Client;
use theme::Art;
use window::Investigation;

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1);

    if args.len() != 0 {
        if !args.eq(["daemon", "serve"]) {
            eprintln!("Usage: shallowthought-desktop");
            return ExitCode::from(2);
        }

        return match desktop::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Cannot start owner. {error}");
                ExitCode::FAILURE
            }
        };
    }

    gpui_kit::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(open);

    ExitCode::SUCCESS
}

fn open(cx: &mut App) {
    gpui_kit::init(cx);
    let load = cx.background_spawn(async { (Client::open(), Art::load()) });

    cx.spawn(async move |cx| {
        let ((client, page), art) = load.await;
        let opened = cx.update(|cx| {
            gpui_kit::open_window(options(cx), cx, move |window, cx| {
                cx.new(|cx| Investigation::new(client, page, art, window, cx))
            })
        });

        match opened.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(error) => {
                eprintln!("Cannot open Shallow Thought. {error}");
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
}

fn options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1280.), px(832.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(360.), px(440.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Shallow Thought".into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(19.), px(23.))),
        }),
        app_id: Some("org.mess-hq.ShallowThought".into()),
        ..Default::default()
    }
}
