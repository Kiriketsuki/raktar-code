mod support;

use support::composer::*;

use std::fs;
use std::sync::Arc;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::composer_texts;
use raktar_app::work_panel_view::WORK_PANEL_CONVERSATION_ID;
use raktar_client::SendMessageReply;
use serde_json::json;
#[gpui::test]
fn s1_text_typed_during_save_survives_success(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s1-save-ok", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    visual.simulate_input("ab");
    support::draw(&mut visual);
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.text, "first");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("ab"));
}

#[gpui::test]
fn s1_text_typed_during_failed_save_survives_with_copy_notice(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s1-save-fail", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    fs::create_dir_all(dir.path().join("thread-texts.json.tmp")).expect("block temp file");
    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    visual.simulate_input("ab");
    support::draw(&mut visual);
    wait_machines_done(&mut visual, window);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("ab"));
    assert!(call.requests().is_empty());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("could not be saved"));
    assert!(tree.contains("Copy message"));
}

#[gpui::test]
fn s3_pending_send_blocks_same_thread_and_allows_another_thread(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s3-machines", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("one");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    wait_send_calls(&mut visual, window, &call, 1);
    visual.simulate_input("more");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(call.requests().len(), 1);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("more"));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(composer_texts::SEND_PENDING_NOTICE_TEXT));
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    visual.simulate_input("two");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 2);
    assert_eq!(requests[1].1.thread_id, OTHER_THREAD_ID);
    assert_eq!(requests[1].1.text, "two");
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.composer_machine_count()
        }),
        2
    );
}

#[gpui::test]
fn s4_accepted_keeps_early_row_until_thread_shows_message(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s4-reply-first", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("hi");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let message_id = requests[0].1.message_id.clone();
    let early = |visual: &mut VisualTestContext, window: AnyWindowHandle| {
        with_main_view(visual, window, |view, _window, cx| {
            view.timeline_early_message_id(cx)
        })
    };
    assert_eq!(
        early(&mut visual, window).as_deref(),
        Some(message_id.as_str())
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Ok(SendMessageReply { cursor: 1 }), cx);
    });
    support::draw(&mut visual);
    assert_eq!(
        early(&mut visual, window).as_deref(),
        Some(message_id.as_str())
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(
                THREAD_ID,
                json!({"runs": [], "items": [user_item(&message_id, "hi")]}),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    assert_eq!(early(&mut visual, window), None);
}

#[gpui::test]
fn s4_message_before_reply_does_not_show_early_row_again(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s4-message-first", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("bye");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let message_id = requests[0].1.message_id.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(
                THREAD_ID,
                json!({"runs": [], "items": [user_item(&message_id, "bye")]}),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Ok(SendMessageReply { cursor: 1 }), cx);
    });
    support::draw(&mut visual);
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early, None);
}

#[gpui::test]
fn s5_early_row_returns_when_its_thread_opens_again(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "s5-route", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("route");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    let message_id = requests[0].1.message_id.clone();
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    let early_b = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early_b, None);
    open_thread(
        &mut visual,
        window,
        THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    let early_a = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early_a.as_deref(), Some(message_id.as_str()));
}

fn click_free_timeline(visual: &mut VisualTestContext) {
    let bounds = visual
        .debug_bounds(WORK_PANEL_CONVERSATION_ID)
        .expect("conversation area");
    let point = gpui::point(
        bounds.origin.x + gpui::px(40.0),
        bounds.origin.y + gpui::px(bounds.size.height.as_f32() * 0.4),
    );
    visual.simulate_click(point, gpui::Modifiers::none());
    support::draw(visual);
}

#[gpui::test]
fn o1_work_panel_timeline_press_keeps_typing_and_paste(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "o1-work-panel", |_| {});
    setup_thread(
        &mut visual,
        window,
        json!({"runs": [], "items": [user_item("m1", "hello")]}),
    );
    assert!(visual.debug_bounds(WORK_PANEL_CONVERSATION_ID).is_some());
    click_free_timeline(&mut visual);
    visual.simulate_input("a");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("a"));
    assert!(composer_focused(&mut visual, window));
    click_free_timeline(&mut visual);
    visual.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("CLIP".to_string()));
    });
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    };
    visual.simulate_keystrokes(paste);
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("aCLIP"));
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("CLIP".to_string())
    );
}

#[gpui::test]
fn o2_second_enter_with_empty_text_does_nothing_and_shows_no_warning(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "o2-double-enter", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("first");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    wait_send_calls(&mut visual, window, &call, 1);
    support::press(&mut visual, "enter");
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(composer_texts::SEND_PENDING_NOTICE_TEXT));
    assert_eq!(call.requests().len(), 1);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn w1_accepted_early_row_drops_when_the_thread_closes(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "w1-accepted-close", |_| {});
    setup_thread(&mut visual, window, json!({"runs": [], "items": []}));
    let call = Arc::new(RecordingSendCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(call.clone());
    });
    visual.simulate_input("old");
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let requests = wait_send_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&requests[0].0, Ok(SendMessageReply { cursor: 1 }), cx);
    });
    support::draw(&mut visual);
    open_thread(
        &mut visual,
        window,
        OTHER_THREAD_ID,
        json!({"runs": [], "items": []}),
    );
    open_thread(
        &mut visual,
        window,
        THREAD_ID,
        json!({"runs": [], "items": [user_item("newest", "newer")]}),
    );
    let early = with_main_view(&mut visual, window, |view, _window, cx| {
        view.timeline_early_message_id(cx)
    });
    assert_eq!(early, None);
}
