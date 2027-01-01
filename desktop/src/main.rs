//! The owner re-enters this exact binary. Dispatch it before GPUI can
//! initialize AppKit, Wayland or X11, even when no display is available.

mod model;
mod settings;
mod theme;
mod window;

use std::{fmt::Display, process::ExitCode};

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
    // With no display, GPUI on Linux can create a window that never draws.
    #[cfg(target_os = "linux")]
    require_window(
        cx.graphical_environment()
            .ok_or("A Wayland or X11 desktop session is required."),
    );

    gpui_kit::init(cx);
    let load = cx.background_spawn(async { (Client::open(), Art::load()) });

    cx.spawn(async move |cx| {
        let ((client, page), art) = load.await;
        let opened = cx.update(|cx| {
            gpui_kit::open_window(options(cx, false), cx, move |window, cx| {
                cx.new(|cx| Investigation::new(client, page, art, window, cx))
            })
        });

        require_window(opened.await);
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}

fn require_window<T>(result: Result<T, impl Display>) {
    if let Err(error) = result {
        eprintln!("Cannot open Shallow Thought. {error}");
        // A normal GPUI quit can terminate the process with success before
        // main regains control. No editor or user work has started here.
        std::process::exit(1);
    }
}

fn options(cx: &App, settings: bool) -> WindowOptions {
    let dimensions = if settings {
        size(px(1060.), px(742.))
    } else {
        size(px(1280.), px(832.))
    };

    let bounds = Bounds::centered(None, dimensions, cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(360.), px(440.))),
        titlebar: Some(TitlebarOptions {
            title: Some(
                if settings {
                    "Settings"
                } else {
                    "Shallow Thought"
                }
                .into(),
            ),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(19.), px(23.))),
        }),
        app_id: Some("org.mess-hq.ShallowThought".into()),
        ..Default::default()
    }
}

#[test]
fn a_failed_window_is_a_runtime_error_for_the_launcher() {
    use std::{env, process::Command};

    if env::var_os("THO_TEST_FAILED_WINDOW").is_some() {
        require_window::<()>(Err("Test window unavailable."));
        return;
    }

    let output = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "a_failed_window_is_a_runtime_error_for_the_launcher",
            "--nocapture",
        ])
        .env_clear()
        .env("THO_TEST_FAILED_WINDOW", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Cannot open Shallow Thought. Test window unavailable.")
    );
}
