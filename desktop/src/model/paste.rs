//! Exercise the real Paste action using the GPUI test platform's private
//! clipboard. Do not read or replace the operator's system clipboard.

use std::{env, process::Command};

use gpui_kit::{AppContext, ClipboardItem, TestAppContext, base::Root, test::TestWindowExt};

use super::{Action, Client, Page};
use crate::{theme::Art, window::Investigation};

const TEXT: &str = "Sweep · 10 µs\n調査 🧪\nStart investigation";

#[gpui_kit::test]
fn paste_survives_a_reopen(cx: &mut TestAppContext) {
    if env::var_os("THO_TEST_PASTE").is_none() {
        let lab = tempfile::tempdir().unwrap();
        let home = lab.path().canonicalize().unwrap().join("state");
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", "model::paste::paste_survives_a_reopen"])
            .env_clear()
            .current_dir(lab.path())
            .env("HOME", lab.path())
            .env("PATH", lab.path())
            .env("THO_HOME", &home)
            .env("THO_TEST_PASTE", "1")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(home.join("drafts.sqlite3").is_file());
        assert!(!home.join("daemon.sock").exists());
        return;
    }

    let home = env::current_dir().unwrap().join("state");
    assert_eq!(env::var_os("THO_HOME").unwrap(), home);
    assert!(!home.exists());
    check_paste(cx, Client::open(), "✓  Saved locally", None);
    let (_, page) = Client::open();
    assert_eq!(page.text, TEXT);
    assert_eq!(page.action(), Some(Action::Settings));
    assert!(page.reading.is_none());
}

#[gpui_kit::test]
fn paste_is_an_edit_even_when_storage_is_unavailable(cx: &mut TestAppContext) {
    check_paste(
        cx,
        (Client::default(), Page::default()),
        "Not saved",
        Some(true),
    );
}

fn check_paste(
    cx: &mut TestAppContext,
    (client, page): (Client, Page),
    status: &str,
    disabled: Option<bool>,
) {
    cx.update(gpui_kit::init);
    let handle = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Investigation::new(client, page, Art::load(), window, cx));
        Root::new(view, window, cx)
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(TEXT.into()));
        window.press("secondary-v", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("input-state").value(), Some(TEXT));
        assert_eq!(window.find("start").disabled(), disabled);
        assert_eq!(window.find("save-status").label(), Some(status));
    })
    .unwrap();
}
