//! A provider-free test of the last drawn frame versus an updated model.

use gpui_kit::{
    AnyWindowHandle, AppContext, Entity, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke,
    MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, base::Root, test::TestWindowExt,
};
use shallowthought::experiment::desktop::{Agent, Disclosure, Request};

use super::{Art, Client, Investigation, Page};

fn offer(id: &str, seconds: u64) -> Disclosure {
    let synthetic = || Agent {
        profile: "double".into(),
        assignment: "Offline".into(),
        cli_version: "1".into(),
        cost_rating: "unknown",
        warning: None,
    };
    Disclosure {
        id: id.into(),
        revision: 1,
        grant: "planning-v2",
        calls: 2,
        seconds,
        planner: synthetic(),
        reviewer: synthetic(),
        question: "Why?".into(),
        escaped_question: None,
        brief: String::new(),
        planner_instructions: String::new(),
        review_instructions: "",
        planner_input: String::new(),
        planner_schema: "",
        review_schema: "",
    }
}

fn composer(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Investigation>) {
    cx.update(gpui_kit::init);
    let page = Page {
        text: "Why?".into(),
        request: Request::Offer(Box::new(offer("displayed", 30))),
        ..Page::default()
    };
    let mut view = None;
    let handle = cx.add_window(|window, cx| {
        let entity =
            cx.new(|cx| Investigation::new(Client::default(), page, Art::load(), window, cx));
        view = Some(entity.clone());
        Root::new(entity, window, cx)
    });
    (handle.into(), view.unwrap())
}

#[gpui_kit::test]
fn failed_settings_open_survives_refresh_in_the_same_editor(cx: &mut TestAppContext) {
    let (handle, view) = composer(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.settings = Some(super::visit::Visit::Opening);
            view.open_failed(window, cx);
            assert!(view.client.is_none());
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).client.is_some());
        assert!(!view.read(cx).starting);
        assert_eq!(window.find("input-state").value(), Some("Why?"));
        assert_eq!(
            window.find("settings-unavailable").label(),
            Some("Could not open Settings. Try again.")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn press_on_an_old_frame_cannot_authorize_replacement_terms(cx: &mut TestAppContext) {
    let (handle, view) = composer(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let position = window.find("start").bounds().center();
        view.update(cx, |view, cx| {
            view.page.request = Request::Offer(Box::new(offer("replacement", 90)));
            cx.notify();
        });
        assert!(window.find("budget").label().unwrap().contains("30 s"));
        // The ordinary test click draws first, which would hide this race.
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        assert!(!view.read(cx).starting);
        assert!(window.find("budget").label().unwrap().contains("90 s"));
        window.click("start", cx);
        assert!(view.read(cx).starting);
    })
    .unwrap();
}

#[gpui_kit::test]
fn keyboard_start_requires_fresh_visible_terms_and_a_clean_press(cx: &mut TestAppContext) {
    let (handle, view) = composer(cx);
    cx.update_window(handle, |_, window, cx| {
        let enter = Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap();

        let down = |is_held| {
            KeyDownEvent {
                keystroke: enter.clone(),
                is_held,
                prefer_character_input: false,
            }
            .to_platform_input()
        };

        let up = || {
            KeyUpEvent {
                keystroke: enter.clone(),
            }
            .to_platform_input()
        };

        let focus = view.read(cx).start_button.clone();
        window.focus(&focus, cx);
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.page.request = Request::Offer(Box::new(offer("replacement", 90)));
            cx.notify();
        });
        window.dispatch_event(down(false), cx);
        window.render_frame(cx);
        window.dispatch_event(up(), cx);
        assert!(!view.read(cx).starting);

        window.dispatch_event(down(false), cx);
        window.dispatch_event(down(true), cx);
        window.dispatch_event(up(), cx);
        assert!(!view.read(cx).starting);

        // Even with exactly the same terms on return, opening Settings
        // retires both halves of a key activation.
        window.dispatch_event(down(false), cx);
        view.update(cx, |view, cx| {
            view.withdraw();
            view.settings = Some(super::visit::Visit::Opening);
            assert!(view.action(cx).is_none());
            view.settings = None;
            view.refresh_needed = true;
            assert!(view.action(cx).is_none());
            view.refresh_needed = false;
            assert!(view.action(cx).is_some());
        });
        window.dispatch_event(up(), cx);
        assert!(!view.read(cx).starting);

        window.focus_next(cx);
        window.render_frame(cx);
        window.focus(&focus, cx);
        window.render_frame(cx);
        window.dispatch_event(down(false), cx);
        window.dispatch_event(up(), cx);
        assert!(view.read(cx).starting);
    })
    .unwrap();
}

// Every action in the reader uses the same press/release path. Reload
// exercises it without manufacturing a privileged confirmation or grant.
#[gpui_kit::test]
fn reader_activation_requires_a_new_press_after_repeat_or_refresh(cx: &mut TestAppContext) {
    use shallowthought::experiment::desktop::{Phase, Reading};

    let (handle, view) = composer(cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.page.reading = Some(Reading {
                id: "offline".into(),
                follow_up: None,
                question: "Why?".into(),
                phase: Phase::Unconfirmed,
                detail: "Receipt unconfirmed".into(),
                plan: None,
            });
            cx.notify();
        });
        let focus = view.read(cx).reader.clone();
        window.focus(&focus, cx);
        window.render_frame(cx);
        window.focus_next(cx);
        window.render_frame(cx);
        assert_eq!(window.find("reload-plan").focused(), Some(true));

        let enter = Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap();

        let down = |is_held| {
            KeyDownEvent {
                keystroke: enter.clone(),
                is_held,
                prefer_character_input: false,
            }
            .to_platform_input()
        };

        let up = || {
            KeyUpEvent {
                keystroke: enter.clone(),
            }
            .to_platform_input()
        };

        window.dispatch_event(down(false), cx);
        window.dispatch_event(down(true), cx);
        window.dispatch_event(up(), cx);
        assert!(view.read(cx).client.is_some());

        window.dispatch_event(down(false), cx);
        view.update(cx, |this, cx| {
            this.withdraw();
            cx.notify();
        });
        window.render_frame(cx);
        window.dispatch_event(up(), cx);
        assert!(view.read(cx).client.is_some());

        window.dispatch_event(down(false), cx);
        window.dispatch_event(up(), cx);
        assert!(view.read(cx).client.is_none());
    })
    .unwrap();
}
