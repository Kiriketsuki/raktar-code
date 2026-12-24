mod support;

use support::composer::*;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::TestAppContext;
use raktar_app::composer_texts;
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry};
use raktar_app::send_machine::SendState;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{ClientError, MessageDelivery, SendMessageReply};
use serde_json::json;

#[gpui::test]
fn b19_b22_b167_a6_send_saves_first_sends_and_steers(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "send-main", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("hello");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "hello");
    assert_eq!(requests[0].1.delivery, MessageDelivery::Automatic);
    assert!(call.saved_before()[0], "the send copy is on disk first");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    let message_id = requests[0].1.message_id.clone();
    with_main_view(&mut visual, window, |view, _window, _cx| {
        assert!(matches!(view.composer_send_state(), SendState::Sent(_)));
    });
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early.as_deref(), Some(message_id.as_str()));
    let command_id = requests[0].0.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Ok(SendMessageReply { cursor: 1 }), cx);
        assert_eq!(view.composer_send_state(), SendState::Idle);
        assert_eq!(view.composer_machine_count(), 0);
    });
    let cleared = wait_for(|| {
        settle_poll(&mut visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .thread_texts
            .environments
            .values()
            .flat_map(|threads| threads.values())
            .flat_map(|entries| entries.iter())
            .any(|entry| entry.message_id.as_deref() == Some(message_id.as_str()))
    });
    assert!(cleared, "accepted send clears the saved copy");
}

#[gpui::test]
fn b22_a6_send_while_run_is_active_uses_steer(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "send-steer", |_| {});
    setup_thread(
        &mut visual,
        window,
        json!({"runs": [{"run_id": "r1", "status": "running"}], "items": []}),
    );
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("steer");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "steer");
    assert_eq!(requests[0].1.delivery, MessageDelivery::Steer);
}

#[gpui::test]
fn b25_e8_refused_send_restores_text_or_offers_copy(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "send-fail", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let temp_root = std::env::temp_dir();
    let call = Arc::new(RecordingSendCall::new(&temp_root));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("first"));
    assert!(composer_undo_depth(&mut visual, window) > 0);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The message was not sent"));
    set_composer_text(&mut visual, window, "");
    visual.simulate_input("second");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 2);
    assert_ne!(requests[1].1.message_id, requests[0].1.message_id);
    support::draw(&mut visual);
    visual.simulate_input("new");
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[1].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("new"));
    assert!(visual.debug_bounds("notice-copy-0").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Copy message"));
    let copy = visual.debug_bounds("notice-copy-0").expect("copy control");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("second".to_string())
    );
}

#[gpui::test]
fn b168_a53_saved_text_restores_and_over_limit_composer_shows_notice(cx: &mut TestAppContext) {
    let big = "a".repeat(BIG_CHARS);
    let entries = SavedThreadTexts {
        environments: BTreeMap::from([(
            ENVIRONMENT_ID.to_string(),
            BTreeMap::from([(
                THREAD_ID.to_string(),
                vec![ThreadTextEntry {
                    text: big.clone(),
                    message_id: None,
                    notice_offered: false,
                    sent_this_run: false,
                }],
            )]),
        )]),
    };
    let (_dir, window, mut visual) = open_window(cx, "saved-thread-text", move |dir| {
        FileStateStore::new(dir.path())
            .save_thread_texts(&entries)
            .expect("save thread texts");
    });
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(big.as_str())
    );
    assert!(
        visual
            .debug_bounds(composer_texts::COMPOSER_LIMIT_NOTICE_ID)
            .is_some()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("character over"));
    let send = visual.debug_bounds("composer-send").expect("send control");
    visual.simulate_click(send.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(big.as_str())
    );
}

#[gpui::test]
fn b168_start_rule_puts_missing_copy_back_into_composer(cx: &mut TestAppContext) {
    let entries = SavedThreadTexts {
        environments: BTreeMap::from([(
            ENVIRONMENT_ID.to_string(),
            BTreeMap::from([(
                THREAD_ID.to_string(),
                vec![ThreadTextEntry {
                    text: "lost message".to_string(),
                    message_id: Some("message-lost".to_string()),
                    notice_offered: false,
                    sent_this_run: false,
                }],
            )]),
        )]),
    };
    let (_dir, window, mut visual) = open_window(cx, "start-copy", move |dir| {
        FileStateStore::new(dir.path())
            .save_thread_texts(&entries)
            .expect("save copy");
    });
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("lost message")
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Copy message"));
}

#[gpui::test]
fn b75_b77_a19_banner_sits_above_thread_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "thread-banner", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::from_secs(1), cx);
        view.poll_at(Duration::from_secs(1), cx);
        view.poll_at(Duration::from_secs(2), cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("standing-notice").is_none());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(Duration::from_secs(3), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    let banner = visual.debug_bounds("standing-notice").expect("banner");
    let composer = visual.debug_bounds("composer-send").expect("composer row");
    assert!(banner.origin.y.as_f32() < composer.origin.y.as_f32());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Reconnecting"));
}

#[gpui::test]
fn b89_b90_unfocused_word_paste_button_and_activation_focus(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "focus-rules", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    assert!(composer_focused(&mut visual, window));
    visual.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("CLIP".to_string()));
    });
    focus_root(&mut visual, window);
    visual.simulate_input("very");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("very"));
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("CLIP".to_string())
    );
    assert!(composer_focused(&mut visual, window));
    focus_root(&mut visual, window);
    visual.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(" pasted".to_string()));
    });
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    };
    visual.simulate_keystrokes(paste);
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("very pasted")
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        let button = view.sidebar_toggle_focus().clone();
        window.focus(&button, cx);
    });
    visual.simulate_input("z");
    support::draw(&mut visual);
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some("very pasted")
    );
    focus_root(&mut visual, window);
    visual.deactivate_window();
    visual.update(|window, _| window.activate_window());
    support::draw(&mut visual);
    assert!(composer_focused(&mut visual, window));
}

#[gpui::test]
fn b90_sidebar_row_focused_by_key_keeps_focus_on_activation(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "b90-key-row", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let row_handle = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_row_focus_handle(THREAD_ID).expect("row focus")
    });
    focus_root(&mut visual, window);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    let mut reached = false;
    for _ in 0..120 {
        visual.update(|window, cx| window.focus_next(cx));
        support::draw(&mut visual);
        let focused = with_main_view(&mut visual, window, |_view, window, cx| window.focused(cx));
        if focused.as_ref() == Some(&row_handle) {
            reached = true;
            break;
        }
    }
    assert!(reached, "tab moves focus to the thread row");
    visual.deactivate_window();
    visual.update(|window, _| window.activate_window());
    support::draw(&mut visual);
    let focused_row = with_main_view(&mut visual, window, |_view, window, cx| {
        window
            .focused(cx)
            .is_some_and(|handle| handle == row_handle.clone())
    });
    assert!(focused_row);
}

#[gpui::test]
fn b90_sidebar_row_pressed_by_pointer_gives_focus_to_composer(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "b90-pointer-row", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let bounds = visual
        .debug_bounds("thread-row:t1")
        .expect("thread row bounds");
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    let row_handle = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_row_focus_handle(THREAD_ID).expect("row focus")
    });
    visual.deactivate_window();
    visual.update(|window, _| window.activate_window());
    support::draw(&mut visual);
    assert!(composer_focused(&mut visual, window));
    let focused_row = with_main_view(&mut visual, window, |_view, window, cx| {
        window
            .focused(cx)
            .is_some_and(|handle| handle == row_handle)
    });
    assert!(!focused_row);
}
