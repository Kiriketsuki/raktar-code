//! Window tests for message links, hints, Tab focus, path references and long-message scrolling.
//! Covers spec 11 B50 to B59, A15 and A16.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::message_text_view::{MessageTextBlockView, MessageTextEvent, MessageTextView};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::url_opener::{AppUrlOpener, UrlOpener};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::file_preview::{TempDir, with_main_view};

const WINDOW_WIDTH: i32 = 1200;
const WINDOW_HEIGHT: i32 = 640;
const HINT_SELECTOR: &str = "message-text-link-hint";
const MAX_TAB_STEPS: usize = 80;
const LONG_PARAGRAPH_COUNT: usize = 36;
const WHEEL_SCROLL_STEP: f32 = 420.0;
const MAX_WHEEL_STEPS: usize = 80;
const DRAG_INSET: f32 = 2.0;

fn copy_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "cmd-c"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "ctrl-c"
    }
}

fn install_recording_opener(cx: &mut TestAppContext) -> Arc<Mutex<Vec<String>>> {
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&opened);
    let opener = UrlOpener::custom(Arc::new(move |url| {
        sink.lock().expect("opened lock").push(url.to_string());
        Ok(())
    }));
    cx.update(|app| app.set_global(AppUrlOpener::new(opener)));
    opened
}

fn thread_with_assistant_message(text: &str) -> ThreadData {
    ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Links thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": "t1", "title": "Links thread" },
            "runs": [
                { "run_id": "r1", "thread_id": "t1", "ordinal": 1, "status": "completed" }
            ],
            "pending_requests": [],
            "items": [
                {
                    "item_id": "u1",
                    "thread_id": "t1",
                    "run_id": "r1",
                    "ordinal": 1,
                    "type": "message",
                    "status": "completed",
                    "body": {
                        "role": "user",
                        "maker": "user",
                        "text": "Show the links.",
                        "created_at": "2026-12-24T10:00:00Z"
                    },
                    "updated_at": "2026-12-24T10:00:00Z"
                },
                {
                    "item_id": "a1",
                    "thread_id": "t1",
                    "run_id": "r1",
                    "ordinal": 2,
                    "type": "message",
                    "status": "completed",
                    "body": {
                        "role": "assistant",
                        "maker": "agent",
                        "text": text,
                        "created_at": "2026-12-24T10:00:01Z"
                    },
                    "updated_at": "2026-12-24T10:00:02Z"
                }
            ]
        }))),
        item_overrides: None,
    }
}

fn open_thread_window(
    cx: &mut TestAppContext,
    name: &str,
    assistant_text: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    open_thread_window_with_data(cx, name, thread_with_assistant_message(assistant_text), &[])
}

fn open_thread_window_with_data(
    cx: &mut TestAppContext,
    name: &str,
    thread: ThreadData,
    open_rows: &[&str],
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Project".to_string(),
            workspace_root: dir.path().to_string_lossy().into_owned(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain("t1", "p1", "Links thread")].into(),
    };
    let open_ids: Vec<String> = open_rows.iter().map(|id| (*id).to_string()).collect();
    with_main_view(&mut visual, window, |view, window, cx| {
        view.welcome_start_without_agent(cx);
        view.apply_shell_event(support::connected_snapshot("env-1"), Duration::ZERO, cx);
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog, cx);
        view.apply_thread_data(Some(thread), cx);
        if !open_ids.is_empty() {
            view.open_timeline_rows(&open_ids, cx);
        }
        view.poll_at(Duration::ZERO, cx);
    });
    for _ in 0..6 {
        support::draw(&mut visual);
    }
    (dir, window, visual)
}

fn a11y_nodes_with_role(tree: &str, role: &str) -> Vec<(String, String)> {
    let root: Value = serde_json::from_str(tree).expect("a11y json");
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return Vec::new();
    };
    nodes
        .values()
        .filter_map(|node| {
            let aria = node.get("aria")?;
            let node_role = aria.get("role").and_then(Value::as_str)?;
            if node_role != role {
                return None;
            }
            let label = aria
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let desc = aria
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            Some((label, desc))
        })
        .collect()
}

fn hint_label(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    a11y_nodes_with_role(&tree, "Tooltip")
        .into_iter()
        .map(|(label, _)| label)
        .find(|label| !label.is_empty())
}

fn tab_until_hint(visual: &mut VisualTestContext, expected_hint: &str) -> bool {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        support::draw(visual);
        if hint_label(visual).as_deref() == Some(expected_hint) {
            return true;
        }
    }
    false
}

fn wheel_timeline(visual: &mut VisualTestContext, delta_y: f32) {
    let bounds = support::bounds_of(visual, "timeline-list").expect("timeline list bounds");
    let center = bounds.center();
    visual.simulate_mouse_move(center, None::<MouseButton>, Modifiers::none());
    visual.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    support::draw(visual);
}

#[gpui::test]
fn b50_b51_b52_a15_web_links_hint_hover_focus_click_mailto_and_javascript(cx: &mut TestAppContext) {
    let opened = install_recording_opener(cx);
    let message = "Visit [https://safe.example.com](https://real.example.org/docs) \
                   or https://bare.example.net/page \
                   or [mail](mailto:user@example.com) \
                   or [blocked](javascript:alert(1)).";
    let (_dir, _window, mut visual) = open_thread_window(cx, "a15", message);

    let tree = support::a11y_tree(&mut visual);
    let links = a11y_nodes_with_role(&tree, "Link");
    assert_eq!(links.len(), 3, "javascript link must not be a link");
    assert_eq!(
        links
            .iter()
            .find(|(label, _)| label == "https://safe.example.com")
            .map(|(_, desc)| desc.as_str()),
        Some("https://real.example.org/docs")
    );
    assert!(
        links
            .iter()
            .any(|(label, _)| label == "https://bare.example.net/page")
    );
    assert!(links.iter().any(|(label, _)| label == "mail"));
    assert!(!links.iter().any(|(label, _)| label == "blocked"));
    assert!(tree.contains("blocked"));

    // Hover the spoofed web link: hint must show the real address.
    let spoofed = support::bounds_of(&mut visual, "message-text-link-0").expect("spoofed link");
    visual.simulate_mouse_move(spoofed.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, HINT_SELECTOR).is_some());
    assert_eq!(
        hint_label(&mut visual).as_deref(),
        Some("https://real.example.org/docs")
    );

    // Move pointer off the link: hint disappears.
    visual.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, HINT_SELECTOR).is_none());

    // Move keyboard focus with Tab onto the spoofed link: hint shows the real address again.
    assert!(
        tab_until_hint(&mut visual, "https://real.example.org/docs"),
        "Tab must reach the web link and show its real address hint"
    );
    assert!(support::bounds_of(&mut visual, HINT_SELECTOR).is_some());

    // Activate focused web link with Enter: system opener gets the real address.
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(
        opened.lock().expect("lock").as_slice(),
        &["https://real.example.org/docs"]
    );

    // Move keyboard focus with Tab onto the bare web URL and activate with Space.
    assert!(
        tab_until_hint(&mut visual, "https://bare.example.net/page"),
        "Tab must reach the bare web link and show its hint"
    );
    support::press(&mut visual, "space");
    support::draw(&mut visual);
    assert_eq!(
        opened.lock().expect("lock").as_slice(),
        &[
            "https://real.example.org/docs",
            "https://bare.example.net/page",
        ]
    );

    // Click bare web URL: system opener gets it again.
    let bare = support::bounds_of(&mut visual, "message-text-link-1").expect("bare link");
    visual.simulate_click(bare.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        opened.lock().expect("lock").as_slice(),
        &[
            "https://real.example.org/docs",
            "https://bare.example.net/page",
            "https://bare.example.net/page",
        ]
    );

    // Click mailto link: opens nothing.
    let mail = support::bounds_of(&mut visual, "message-text-link-2").expect("mail link");
    visual.simulate_click(mail.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(opened.lock().expect("lock").len(), 3);
}

#[gpui::test]
fn b53_b54_b55_b56_b57_b58_b59_a16_path_references_labels_hints_and_code_block(
    cx: &mut TestAppContext,
) {
    let _opened = install_recording_opener(cx);
    let message = "Check `src/main.rs:12`, `./notes`, `Makefile:3`, \
                   `example.com:8080`, `1.2.3`, `$HOME/a.txt`.\n\n\
                   Read [the guide](docs/guide.md) and /tmp/report.md.\n\n\
                   Compare `crates/a/lib.rs:5` and `crates/b/lib.rs:9`.\n\n\
                   ```rust\n\
                   // src/in_code.rs:4 and /tmp/in_code.md\n\
                   ```\n";
    let (_dir, window, mut visual) = open_thread_window(cx, "a16-window", message);

    let tree = support::a11y_tree(&mut visual);
    let links = a11y_nodes_with_role(&tree, "Link");
    let labels: Vec<&str> = links.iter().map(|(label, _)| label.as_str()).collect();
    assert!(labels.contains(&"main.rs:12"));
    assert!(labels.contains(&"notes"));
    assert!(labels.contains(&"Makefile:3"));
    assert!(labels.contains(&"the guide"));
    assert!(labels.contains(&"report.md"));
    assert!(labels.contains(&"a/lib.rs:5"));
    assert!(labels.contains(&"b/lib.rs:9"));
    assert!(!labels.contains(&"example.com:8080"));
    assert!(!labels.contains(&"1.2.3"));
    assert!(!labels.contains(&"$HOME/a.txt"));
    assert!(!labels.contains(&"in_code.rs:4"));
    assert!(!labels.contains(&"in_code.md"));
    assert_eq!(links.len(), 7);

    // Hover Markdown link with custom words: hint shows full path docs/guide.md.
    let guide = support::bounds_of(&mut visual, "message-text-link-3").expect("guide link");
    visual.simulate_mouse_move(guide.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(hint_label(&mut visual).as_deref(), Some("docs/guide.md"));

    // Click src/main.rs:12: opens preview tab for src/main.rs at line 12.
    let main_ref = support::bounds_of(&mut visual, "message-text-link-0").expect("main.rs link");
    visual.simulate_click(main_ref.center(), Modifiers::none());
    support::draw(&mut visual);

    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert!(state.is_open());
    let active = state.active_tab().expect("active preview tab");
    assert_eq!(active.title(), "main.rs");
    assert_eq!(active.preview_line_target(), Some(12));
}

#[gpui::test]
fn b51_b58_b59_long_message_below_fold_scroll_tab_hint_and_press(cx: &mut TestAppContext) {
    let _opened = install_recording_opener(cx);
    let mut paragraphs = Vec::with_capacity(LONG_PARAGRAPH_COUNT + 1);
    for index in 0..LONG_PARAGRAPH_COUNT {
        paragraphs.push(format!(
            "Section {index}: read [docs {index}](https://example.org/section/{index}) \
             and inspect `crates/part_{index}/src/file_{index}.rs:4` for details about the build."
        ));
    }
    paragraphs
        .push("Final target far below the fold: open `crates/deep/target.rs:18` now.".to_string());
    let long_message = paragraphs.join("\n\n");
    let target_link_id = LONG_PARAGRAPH_COUNT * 2;
    let target_selector = format!("message-text-link-{target_link_id}");

    let (_dir, window, mut visual) = open_thread_window(cx, "long-message", &long_message);

    // Scroll to the top of the long message so the final target lies well below the fold.
    for _ in 0..MAX_WHEEL_STEPS {
        if support::bounds_of(&mut visual, "message-text-link-0").is_some() {
            break;
        }
        wheel_timeline(&mut visual, WHEEL_SCROLL_STEP);
    }
    assert!(
        support::bounds_of(&mut visual, "message-text-link-0").is_some(),
        "top link must be in view"
    );
    assert!(
        support::bounds_of(&mut visual, &target_selector).is_none(),
        "far-down target reference must start below the fold"
    );

    // Scroll down until the far-down target reference enters the viewport.
    for _ in 0..MAX_WHEEL_STEPS {
        if support::bounds_of(&mut visual, &target_selector).is_some() {
            break;
        }
        wheel_timeline(&mut visual, -WHEEL_SCROLL_STEP);
    }
    assert!(
        support::bounds_of(&mut visual, &target_selector).is_some(),
        "far-down target reference must come into view after scrolling"
    );

    // Give keyboard focus to the far-down reference with Tab, check its hint, and press it.
    assert!(
        tab_until_hint(&mut visual, "crates/deep/target.rs:18"),
        "Tab must reach the far-down reference and show its full path hint"
    );
    support::press(&mut visual, "enter");
    support::draw(&mut visual);

    let state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    assert!(state.is_open());
    let active = state.active_tab().expect("active preview tab");
    assert_eq!(active.title(), "target.rs");
    assert_eq!(active.preview_line_target(), Some(18));
}

fn thread_with_reasoning_link(reasoning_text: &str) -> ThreadData {
    ThreadData {
        environment_id: Some("env-1".to_string()),
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Reasoning links".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": { "thread_id": "t1", "title": "Reasoning links" },
            "runs": [
                { "run_id": "r1", "thread_id": "t1", "ordinal": 1, "status": "running" }
            ],
            "pending_requests": [],
            "items": [
                {
                    "item_id": "reason-1",
                    "thread_id": "t1",
                    "run_id": "r1",
                    "ordinal": 1,
                    "type": "reasoning",
                    "status": "completed",
                    "body": {
                        "text": reasoning_text,
                        "created_at": "2026-12-24T10:00:00Z"
                    },
                    "updated_at": "2026-12-24T10:00:01Z"
                }
            ]
        }))),
        item_overrides: None,
    }
}

#[gpui::test]
fn b14_b48_b51_f3_reasoning_row_shows_single_link_hint(cx: &mut TestAppContext) {
    let _opened = install_recording_opener(cx);
    let data = thread_with_reasoning_link(
        "Check [https://safe.example.com](https://real.example.org/thought) first.",
    );
    let (_dir, _window, mut visual) =
        open_thread_window_with_data(cx, "reasoning-hint", data, &["reason-1"]);

    let link = support::bounds_of(&mut visual, "message-text-link-0").expect("reasoning link");
    visual.simulate_mouse_move(link.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    let hover_tooltips = a11y_nodes_with_role(&support::a11y_tree(&mut visual), "Tooltip");
    assert_eq!(hover_tooltips.len(), 1, "expected one tooltip on hover");
    assert_eq!(hover_tooltips[0].0, "https://real.example.org/thought");

    visual.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert!(a11y_nodes_with_role(&support::a11y_tree(&mut visual), "Tooltip").is_empty());

    assert!(
        tab_until_hint(&mut visual, "https://real.example.org/thought"),
        "Tab must focus the link inside the open reasoning row"
    );
    let focus_tooltips = a11y_nodes_with_role(&support::a11y_tree(&mut visual), "Tooltip");
    assert_eq!(focus_tooltips.len(), 1, "expected one tooltip on focus");
    assert_eq!(focus_tooltips[0].0, "https://real.example.org/thought");
}

#[gpui::test]
fn b51_f4_hosted_hover_emits_without_notifying_source_observers(cx: &mut TestAppContext) {
    let observes = Arc::new(Mutex::new(0usize));
    let hover_events = Arc::new(Mutex::new(0usize));
    let obs_counter = Arc::clone(&observes);
    let hover_counter = Arc::clone(&hover_events);
    let source_slot = Arc::new(Mutex::new(None));
    let fill_slot = Arc::clone(&source_slot);
    let (_block_view, visual) = cx.add_window_view(move |_window, cx| {
        let source = cx.new(|cx| {
            MessageTextView::new(
                "Visit [docs](https://real.example.org/docs) now.",
                false,
                cx,
            )
            .without_own_hint()
        });
        *fill_slot.lock().expect("source slot") = Some(source.clone());
        MessageTextBlockView::new(source, 0, cx)
    });
    let source = source_slot
        .lock()
        .expect("source slot")
        .clone()
        .expect("hosted source");
    visual.update(|_window, cx| {
        cx.observe(&source, move |_entity, _cx| {
            *obs_counter.lock().expect("observe lock") += 1;
        })
        .detach();
        cx.subscribe(&source, move |_entity, event: &MessageTextEvent, _cx| {
            if matches!(event, MessageTextEvent::HoverChanged) {
                *hover_counter.lock().expect("hover lock") += 1;
            }
        })
        .detach();
    });
    for _ in 0..4 {
        support::draw(visual);
    }
    *observes.lock().expect("observe lock") = 0;

    let link = support::bounds_of(visual, "message-text-link-0").expect("hosted link");
    visual.simulate_mouse_move(link.center(), None::<MouseButton>, Modifiers::none());
    support::draw(visual);

    assert_eq!(*hover_events.lock().expect("hover lock"), 1);
    assert_eq!(*observes.lock().expect("observe lock"), 0);
    assert!(a11y_nodes_with_role(&support::a11y_tree(visual), "Tooltip").is_empty());
}

#[gpui::test]
fn b62_f6_drag_selection_and_copy_beside_link(cx: &mut TestAppContext) {
    let _opened = install_recording_opener(cx);
    let message = "See `src/main.rs:12` for details here.";
    let (_dir, _window, mut visual) = open_thread_window(cx, "drag-beside-link", message);

    let part = support::bounds_of(&mut visual, "message-text-part-0-2")
        .expect("plain text piece beside link");
    let start = point(part.origin.x + px(DRAG_INSET), part.center().y);
    let end = point(part.right() - px(DRAG_INSET), part.center().y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);

    visual.simulate_keystrokes(copy_shortcut());
    support::draw(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied selection beside link");
    assert!(
        copied.contains("details"),
        "expected copied text beside link to include details, got {copied:?}"
    );
}

#[gpui::test]
fn b51_r2_n2_standalone_message_text_view_shows_own_tooltip_on_hover(cx: &mut TestAppContext) {
    let (_view, visual) = cx.add_window_view(|_window, cx| {
        MessageTextView::new(
            "Check [https://safe.example.com](https://real.example.org/standalone).",
            false,
            cx,
        )
    });
    for _ in 0..4 {
        support::draw(visual);
    }

    let link = support::bounds_of(visual, "message-text-link-0").expect("standalone link");
    visual.simulate_mouse_move(link.center(), None::<MouseButton>, Modifiers::none());
    support::draw(visual);

    let tooltips = a11y_nodes_with_role(&support::a11y_tree(visual), "Tooltip");
    assert_eq!(tooltips.len(), 1, "standalone view must show one tooltip");
    assert_eq!(tooltips[0].0, "https://real.example.org/standalone");

    visual.simulate_mouse_move(
        point(px(2.0), px(2.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(visual);
    assert!(a11y_nodes_with_role(&support::a11y_tree(visual), "Tooltip").is_empty());
}

#[gpui::test]
fn b62_r2_n3_drag_selection_and_copy_beside_link_with_cjk_and_emoji(cx: &mut TestAppContext) {
    let _opened = install_recording_opener(cx);
    let message = "日本🚀 [docs](https://example.com) café🎉";
    let (_dir, _window, mut visual) = open_thread_window(cx, "drag-cjk-emoji", message);

    let before = support::bounds_of(&mut visual, "message-text-part-0-0")
        .expect("CJK and emoji text before link");
    let start_before = point(before.origin.x + px(DRAG_INSET), before.center().y);
    let end_before = point(before.right() - px(DRAG_INSET), before.center().y);
    visual.simulate_mouse_down(start_before, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end_before, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end_before, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_keystrokes(copy_shortcut());
    support::draw(&mut visual);
    let copied_before = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied CJK and emoji before link");
    assert!(
        copied_before.contains('日')
            || copied_before.contains('本')
            || copied_before.contains('🚀'),
        "expected copied text before link to come from 日本🚀, got {copied_before:?}"
    );

    let after = support::bounds_of(&mut visual, "message-text-part-0-2")
        .expect("accented and emoji text after link");
    let start_after = point(after.origin.x + px(DRAG_INSET), after.center().y);
    let end_after = point(after.right() - px(DRAG_INSET), after.center().y);
    visual.simulate_mouse_down(start_after, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end_after, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end_after, MouseButton::Left, Modifiers::none());
    support::draw(&mut visual);
    visual.simulate_keystrokes(copy_shortcut());
    support::draw(&mut visual);
    let copied_after = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied accented and emoji after link");
    assert!(
        copied_after.contains("café") || copied_after.contains("fé") || copied_after.contains('🎉'),
        "expected copied text after link to come from café🎉, got {copied_after:?}"
    );
}

#[gpui::test]
fn b50_failed_web_link_open_shows_error_notice_with_reason(cx: &mut TestAppContext) {
    let opener = UrlOpener::custom(Arc::new(|_url| {
        Err("could not start the system browser: NotFound".to_string())
    }));
    cx.update(|app| app.set_global(AppUrlOpener::new(opener)));
    let (_dir, _window, mut visual) = open_thread_window(
        cx,
        "link-open-failed",
        "Visit [example](https://example.com/missing-opener).",
    );

    let link = support::bounds_of(&mut visual, "message-text-link-0").expect("web link");
    visual.simulate_click(link.center(), Modifiers::none());
    support::draw(&mut visual);

    assert!(
        support::bounds_of(&mut visual, "notice-item-0").is_some(),
        "missing browser opener must show an error notice"
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains("Could not open the link: could not start the system browser: NotFound"),
        "expected link open error notice in accessibility tree, got: {tree}"
    );
    assert!(
        support::bounds_of(&mut visual, "notice-reason-copy-0").is_some(),
        "link open error notice must offer the copy reason control"
    );
}
