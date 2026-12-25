//! Window tests for second-review findings U1, U2, U3, U7, U8 and U9.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, EntityInputHandler, Modifiers, TestAppContext, VisualTestContext,
    Window, px, size,
};
use raktar_app::add_step;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::chooser_texts;
use raktar_app::control_look::{focus_mark_visible, install_focus_origin};
use raktar_app::control_look_rule::ControlKind;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::Route;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::{WORK_PANEL_OVERLAY_ID, WORK_PANEL_PANEL_ID};
use raktar_client::{CatalogPhase, FileContentResult, ThreadPhase};
use serde_json::{Value, json};
use support::agent::{agent_environment, apply_environment};
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, THREAD_ID, TempDir, composer_focused, connected_snapshot,
    live_catalog,
};

const ZERO: Duration = Duration::ZERO;
const TAB_LIMIT: usize = 60;
const APPROVE_REQ_1: &str = "timeline-approval-approve-req-1";
const APPROVE_REQ_2: &str = "timeline-approval-approve-req-2";
const THOUGHT_ROW: &str = "timeline-tool-row-th1";
const THOUGHT_DETAIL: &str = "timeline-tool-detail-th1";
const THOUGHT_TEXT: &str = "timeline-tool-detail-text-th1";

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_sized(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("ready", 2)),
            ZERO,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    draw_frames(&mut visual);
    (dir, window, visual)
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        support::draw(visual);
    }
}

fn focused_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(key)?
        .get("element_id")?
        .as_str()
        .map(support::normalize_element_id)
        .map(str::to_string)
}

fn tab_until_id(visual: &mut VisualTestContext, target: &str) {
    for _ in 0..TAB_LIMIT {
        if focused_id(visual).as_deref() == Some(target) {
            return;
        }
        support::press(visual, "tab");
        draw_frames(visual);
    }
    panic!("Tab did not reach {target}; last={:?}", focused_id(visual));
}

fn approval_data(request_id: Option<&str>, revision: u64) -> ThreadData {
    let (pending, items) = match request_id {
        Some(req) => (
            vec![json!({
                "request_id": req,
                "kind": "command",
                "state": "pending",
                "answer_state": "live",
                "created_at": "2027-01-01T00:00:01Z"
            })],
            vec![json!({
                "item_id": format!("request:{req}"),
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 1,
                "type": "approval_request",
                "status": "waiting",
                "body": {
                    "request_id": req,
                    "kind": "command",
                    "detail": "cargo test",
                    "reason": "Run tests",
                    "paths_unknown": false,
                    "started_at": "2027-01-01T00:00:01Z"
                },
                "updated_at": "2027-01-01T00:00:01Z"
            })],
        ),
        None => (Vec::new(), Vec::new()),
    };
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": {
                "thread_id": THREAD_ID,
                "title": "Thread",
                "provider": "local",
                "model": "m0",
                "permission_mode": "ask_first"
            },
            "runs": [],
            "pending_requests": pending,
            "items": items
        }))),
        item_overrides: None,
    }
}

fn open_approval_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    request_id: Option<&str>,
) {
    with_main(visual, window, |view, window, cx| {
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_data(request_id, 1)), cx);
    });
    draw_frames(visual);
}

#[gpui::test]
fn u1_settings_close_returns_to_approve_but_resize_and_card_change_go_to_composer(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_sized(cx, "u1-approval-return", 1200, 760);
    open_approval_thread(&mut visual, window, Some("req-1"));

    // Close settings by key: focus returns to Approve with keyboard focus mark.
    tab_until_id(&mut visual, APPROVE_REQ_1);
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    draw_frames(&mut visual);
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);
    assert_eq!(focused_id(&mut visual).as_deref(), Some(APPROVE_REQ_1));
    let focused = visual
        .update(|window, cx| window.focused(cx))
        .expect("approve focus");
    assert!(visual.update(|window, cx| focus_mark_visible(
        &focused,
        ControlKind::Button,
        window,
        cx
    )));

    // Close settings by button press: focus returns to Approve with keyboard focus mark.
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    draw_frames(&mut visual);
    let close_bounds = visual
        .debug_bounds("settings-close")
        .expect("settings close button");
    visual.simulate_click(close_bounds.center(), Modifiers::none());
    draw_frames(&mut visual);
    assert_eq!(focused_id(&mut visual).as_deref(), Some(APPROVE_REQ_1));
    let focused_after_press = visual
        .update(|window, cx| window.focused(cx))
        .expect("approve focus after close press");
    assert!(visual.update(|window, cx| focus_mark_visible(
        &focused_after_press,
        ControlKind::Button,
        window,
        cx
    )));

    // Card changed while settings was open -> composer, never Approve.
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
        view.apply_thread_data(Some(approval_data(Some("req-2"), 2)), cx);
    });
    draw_frames(&mut visual);
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);
    assert!(composer_focused(&mut visual, window));
    assert_ne!(focused_id(&mut visual).as_deref(), Some(APPROVE_REQ_2));

    // Request ended while settings was open -> composer.
    tab_until_id(&mut visual, APPROVE_REQ_2);
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
        view.apply_thread_data(Some(approval_data(None, 3)), cx);
    });
    draw_frames(&mut visual);
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);
    assert!(composer_focused(&mut visual, window));
}

#[gpui::test]
fn u1_window_resize_alone_never_moves_focus_to_approve(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "u1-resize-composer", 640, 700);
    open_approval_thread(&mut visual, window, Some("req-1"));
    tab_until_id(&mut visual, APPROVE_REQ_1);

    // Open narrow sidebar overlay while Approve was focused, then widen window.
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    visual.simulate_resize(size(px(1200.0), px(700.0)));
    visual.run_until_parked();
    draw_frames(&mut visual);
    assert!(
        composer_focused(&mut visual, window),
        "window resize alone must focus composer, not Approve"
    );
    assert_ne!(focused_id(&mut visual).as_deref(), Some(APPROVE_REQ_1));
}

#[gpui::test]
fn u2_open_ime_composition_blocks_tab_in_composer_settings_and_add_step(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "u2-ime-capture", 1200, 760);
    open_approval_thread(&mut visual, window, None);

    // 1. Main composer with open composition: root capture ignores Tab and keeps composition.
    let composer_field = with_main(&mut visual, window, |view, window, cx| {
        let field = view
            .composer_view()
            .expect("composer")
            .read(cx)
            .field()
            .clone();
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        });
        field
    });
    draw_frames(&mut visual);
    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(composer_field.read_with(&visual, |f, _| f.composition_range().is_some()));
    assert!(composer_focused(&mut visual, window));

    // 2. Settings Providers executable field with open composition.
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    draw_frames(&mut visual);
    let exec_field = with_main(&mut visual, window, |view, window, cx| {
        let field = view
            .settings_screen()
            .read(cx)
            .providers_page()
            .read(cx)
            .executable_field()
            .expect("providers executable field");
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace_and_mark_text_in_range(None, "ka", None, window, cx);
        });
        field
    });
    draw_frames(&mut visual);
    let exec_focus = exec_field.read_with(&visual, |f, _| f.focus_handle().clone());
    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(visual.update(|w, _| exec_focus.is_focused(w)));
    assert!(exec_field.read_with(&visual, |f, _| f.composition_range().is_some()));
    support::press(&mut visual, "escape");
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);

    // 3. AddStep folder field with open composition.
    with_main(&mut visual, window, |view, window, cx| {
        add_step::open_add_project(view, window, cx);
    });
    draw_frames(&mut visual);
    let add_field = with_main(&mut visual, window, |view, window, cx| {
        let field = view.add_step().read(cx).folder_field().expect("add field");
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace_and_mark_text_in_range(None, "sa", None, window, cx);
        });
        field
    });
    draw_frames(&mut visual);
    let add_focus = add_field.read_with(&visual, |f, _| f.focus_handle().clone());
    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    assert!(visual.update(|w, _| add_focus.is_focused(w)));
    assert!(add_field.read_with(&visual, |f, _| f.composition_range().is_some()));
}

#[gpui::test]
fn u3_narrow_single_overlay_modal_blocks_sidebar_and_last_tab_stays_in_overlay(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_sized(cx, "u3-overlays", 640, 700);
    open_approval_thread(&mut visual, window, None);

    // U3a: opening work panel closes sidebar overlay, and vice versa.
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    with_main(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);

    // U3b: while a modal part is open, the sidebar shortcut and toggle do nothing.
    with_main(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
    });
    draw_frames(&mut visual);
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    support::press(&mut visual, toggle);
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    with_main(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);

    // U3c: closing the last tab of the narrow work panel overlay keeps focus in overlay.
    with_main(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    draw_frames(&mut visual);
    let read_id = with_main(&mut visual, window, |view, _, _| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_preview().map(|p| p.read_number))
            .expect("preview read id")
    });
    with_main(&mut visual, window, |view, _, cx| {
        view.apply_work_panel_preview_result(
            read_id,
            Ok(FileContentResult {
                file_path: "src/lib.rs".to_string(),
                contents: "fn ok() {}\n".to_string(),
                size_in_bytes: 11,
                is_truncated: false,
                is_read_only: None,
            }),
            cx,
        );
    });
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_some());
    with_main(&mut visual, window, |view, window, cx| {
        view.close_active_work_panel_tab(window, cx);
    });
    draw_frames(&mut visual);
    let overlay_open = visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_some();
    let in_overlay = with_main(&mut visual, window, |view, window, _| {
        view.work_panel_has_focus(window)
    });
    assert!(
        !overlay_open || in_overlay,
        "focus must stay in overlay or overlay must close, never behind backdrop"
    );
    assert!(
        !overlay_open && composer_focused(&mut visual, window),
        "closing last tab closes the overlay and returns focus to composer"
    );
}

fn dispatch_held_key(visual: &mut VisualTestContext, key: &'static str) {
    support::key_down(visual, key, true);
    support::key_up(visual, key);
    draw_frames(visual);
}

#[gpui::test]
fn u7_held_enter_and_space_do_not_choose_or_open_in_chooser_and_mode_lists(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_sized(cx, "u7-held", 500, 600);
    open_approval_thread(&mut visual, window, None);
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    draw_frames(&mut visual);

    let chooser_bounds = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser button");
    visual.simulate_click(chooser_bounds.center(), Modifiers::none());
    draw_frames(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );

    dispatch_held_key(&mut visual, "enter");
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
    dispatch_held_key(&mut visual, "space");
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );

    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    dispatch_held_key(&mut visual, "enter");
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());
    dispatch_held_key(&mut visual, "space");
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());

    support::press(&mut visual, "enter");
    draw_frames(&mut visual);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
    dispatch_held_key(&mut visual, "enter");
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
    dispatch_held_key(&mut visual, "space");
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
}

#[gpui::test]
fn u8_single_wrapped_paragraph_thought_overflow_uses_drawn_scroll_handle(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_sized(cx, "u8-thought-wrap", 1000, 700);
    let wrapped =
        "wrapped reasoning sentence that wraps across many lines without newlines. ".repeat(36);
    let data = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Alpha".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": {"thread_id": THREAD_ID, "title": "Alpha"},
            "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
            "pending_requests": [],
            "items": [{
                "item_id": "th1",
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 1,
                "type": "reasoning",
                "status": "completed",
                "body": {"text": wrapped},
                "updated_at": "2027-01-01T00:00:01Z"
            }]
        }))),
        item_overrides: None,
    };
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(
            CatalogData {
                phase: CatalogPhase::Live,
                projects: vec![ProjectRow {
                    project_id: PROJECT_ID.to_string(),
                    title: "Work".to_string(),
                    workspace_root: "/work".to_string(),
                    updated_at: None,
                }]
                .into(),
                threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Alpha")].into(),
            },
            cx,
        );
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(data), cx);
    });
    draw_frames(&mut visual);
    let row = visual.debug_bounds(THOUGHT_ROW).expect("thought row");
    visual.simulate_click(row.center(), Modifiers::none());
    draw_frames(&mut visual);
    let outer = visual.debug_bounds(THOUGHT_DETAIL).expect("thought box");
    let inner = visual.debug_bounds(THOUGHT_TEXT).expect("thought text");
    assert!(inner.size.height > outer.size.height);
    tab_until_id(&mut visual, THOUGHT_DETAIL);
    let before = visual.debug_bounds(THOUGHT_TEXT).expect("before").origin.y;
    support::press(&mut visual, "down");
    draw_frames(&mut visual);
    let after = visual.debug_bounds(THOUGHT_TEXT).expect("after").origin.y;
    assert!(after < before, "down key did not scroll thought detail");
}

#[gpui::test]
fn u9_notice_above_settings_dialog_and_add_step_is_in_tab_round_after_modal(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_sized(cx, "u9-notice-modals", 1200, 760);
    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
        view.push_notice(
            Notice::timed("u9-1", NoticeKind::Info, "Saved").with_copy("copy"),
            cx,
        );
    });
    draw_frames(&mut visual);
    tab_until_id(&mut visual, "notice-close-u9-1");

    // Open Restore Defaults dialog above Settings while notice is visible.
    let restore = visual
        .debug_bounds("settings-restore-defaults")
        .expect("restore button");
    visual.simulate_click(restore.center(), Modifiers::none());
    draw_frames(&mut visual);
    tab_until_id(&mut visual, "dialog-confirm");
    support::press(&mut visual, "tab");
    draw_frames(&mut visual);
    let after_dialog = focused_id(&mut visual).unwrap_or_default();
    assert!(
        after_dialog.starts_with("notice-"),
        "notice must follow dialog controls in Tab round, got {after_dialog}"
    );
    support::press(&mut visual, "escape");
    support::press(&mut visual, "escape");
    draw_frames(&mut visual);

    // Open AddStep with a visible notice.
    with_main(&mut visual, window, |view, window, cx| {
        add_step::open_add_project(view, window, cx);
    });
    draw_frames(&mut visual);
    tab_until_id(&mut visual, "notice-close-u9-1");
}

#[gpui::test]
fn p609_locked_controls_use_shared_look_and_focus_goes_to_composer_not_card(
    cx: &mut TestAppContext,
) {
    struct StubAnswerPort;
    impl raktar_app::approval_card::ApprovalAnswerPort for StubAnswerPort {
        fn start_answer(
            &mut self,
            _call: raktar_app::approval_card::ApprovalAnswerCall,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    let (_dir, window, mut visual) = open_sized(cx, "p609-locked-focus", 1200, 760);
    open_approval_thread(&mut visual, window, Some("req-1"));
    with_main(&mut visual, window, |view, _window, cx| {
        view.set_timeline_answer_port(Box::new(StubAnswerPort), cx);
        view.replace_composer_text("Locking controls during send", cx);
    });
    draw_frames(&mut visual);

    // Focus the permission mode control while a live approval card is visible.
    tab_until_id(&mut visual, chooser_texts::MODE_CONTROL_ID);
    assert_eq!(
        focused_id(&mut visual).as_deref(),
        Some(chooser_texts::MODE_CONTROL_ID)
    );

    // Trigger send while mode control holds focus -> controls lock during decline.
    with_main(&mut visual, window, |view, _window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |_, cx| {
            cx.emit(raktar_app::composer_view::ComposerEvent::Send);
        });
    });
    draw_frames(&mut visual);

    // Locked control focus must move to composer, NEVER to the approval card.
    assert!(
        composer_focused(&mut visual, window),
        "locking focused mode control must move focus to composer"
    );
    assert_ne!(focused_id(&mut visual).as_deref(), Some(APPROVE_REQ_1));

    // Locked controls carry both Disabled and their own reason for screen readers.
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(raktar_app::shared_texts::DISABLED_DESCRIPTION));
    assert!(tree.contains(raktar_app::composer_texts::SEND_DISABLED_PENDING));

    // Locked mode, chooser, and Send controls have no Tab stops.
    for _ in 0..24 {
        support::press(&mut visual, "tab");
        draw_frames(&mut visual);
        let id = focused_id(&mut visual).unwrap_or_default();
        assert_ne!(id, chooser_texts::MODE_CONTROL_ID);
        assert_ne!(id, chooser_texts::CHOOSER_CONTROL_ID);
        assert_ne!(id, "composer-send");
    }

    // Pressing Send while still sending still triggers the pending send notice.
    let send_bounds = visual.debug_bounds("composer-send").expect("send button");
    visual.simulate_click(send_bounds.center(), Modifiers::none());
    draw_frames(&mut visual);
    let notices = with_main(&mut visual, window, |view, _window, cx| {
        view.notice_texts(cx)
    });
    assert!(
        !notices.is_empty(),
        "clicking Send while still sending must show a notice"
    );
}
