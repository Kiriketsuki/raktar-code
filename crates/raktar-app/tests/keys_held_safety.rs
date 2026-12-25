//! Window tests for W1 (held Enter/Space safety guard) and W2 (single click handler on mode header).

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent, Keystroke, Modifiers,
    PlatformInput, Role, TestAppContext, VisualTestContext, Window, div, rgb,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::ThreadData;
use raktar_app::chooser_texts;
use raktar_app::control_look::{
    control_focus_handle, handle_window_tab, install_focus_origin, with_window_focus_watcher,
};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::menu::{MenuEntry, MenuEvent, MenuView};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{Theme, palette_for};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ApprovalDecision, SetThreadPermissionModeInput, ThreadPhase};
use serde_json::{Value, json};
use support::agent::agent_environment;
use support::composer::{
    ENVIRONMENT_ID, RecordingSendCall, THREAD_ID, TempDir, composer_text, connected_snapshot,
    live_catalog,
};

const ZERO: Duration = Duration::ZERO;
const TAB_LIMIT: usize = 60;
const APPROVE_ID: &str = "timeline-approval-approve-req-1";
const DECLINE_ID: &str = "timeline-approval-decline-req-1";
const SEND_ID: &str = "composer-send";

type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

struct RecordingAnswerPort {
    calls: AnswerCalls,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn len(&self) -> usize {
        self.calls.lock().expect("mode calls").len()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput) {
        self.calls
            .lock()
            .expect("mode calls")
            .push((command_id, input));
    }
}

struct ThreadFixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    answers: AnswerCalls,
    send_call: Arc<RecordingSendCall>,
    mode_call: Arc<RecordingModeCall>,
}

fn with_main<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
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
    panic!("Tab did not reach {target}, last={:?}", focused_id(visual));
}

fn open_approval_fixture(cx: &mut TestAppContext, name: &str) -> ThreadFixture {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: 1200,
        height: 760,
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

    let answers: AnswerCalls = Rc::new(RefCell::new(Vec::new()));
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    let mode_call = Arc::new(RecordingModeCall::default());
    let data = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 1,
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
            "runs": [{"run_id": "r1", "ordinal": 1, "status": "running"}],
            "pending_requests": [{
                "request_id": "req-1",
                "kind": "command",
                "state": "pending",
                "answer_state": "live",
                "created_at": "2027-01-01T00:00:01Z"
            }],
            "items": [{
                "item_id": "request:req-1",
                "thread_id": THREAD_ID,
                "run_id": "r1",
                "ordinal": 1,
                "type": "approval_request",
                "status": "waiting",
                "body": {
                    "request_id": "req-1",
                    "kind": "command",
                    "detail": "cargo test",
                    "reason": "Run tests",
                    "paths_unknown": false,
                    "started_at": "2027-01-01T00:00:01Z"
                },
                "updated_at": "2027-01-01T00:00:01Z"
            }]
        }))),
        item_overrides: None,
    };

    let answer_port = RecordingAnswerPort {
        calls: Rc::clone(&answers),
    };
    with_main(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(
            ShellEvent::Environment(agent_environment("ready", 2)),
            ZERO,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
        view.set_timeline_answer_port(Box::new(answer_port), cx);
        view.set_send_call(send_call.clone());
        view.set_set_permission_mode_call(mode_call.clone());
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(data), cx);
        view.replace_composer_text("Hold guard message", cx);
    });
    draw_frames(&mut visual);
    ThreadFixture {
        _dir: dir,
        window,
        visual,
        answers,
        send_call,
        mode_call,
    }
}

fn assert_nothing_triggered(fixture: &ThreadFixture, label: &str) {
    assert!(
        fixture.answers.borrow().is_empty(),
        "{label}: unexpected approval answer calls: {:?}",
        fixture.answers.borrow()
    );
    assert!(
        fixture.send_call.requests().is_empty(),
        "{label}: unexpected send calls"
    );
    assert_eq!(fixture.mode_call.len(), 0, "{label}: unexpected mode calls");
}

#[gpui::test]
fn w1_a_held_key_from_another_control_tabbed_to_approve_decline_or_send_does_nothing(
    cx: &mut TestAppContext,
) {
    for key in ["space", "enter"] {
        for target in [APPROVE_ID, DECLINE_ID, SEND_ID] {
            let mut f = open_approval_fixture(cx, &format!("w1-a-{key}-{target}"));
            // Focus another control, hold key down, Tab to target, send one repeat, release.
            with_main(&mut f.visual, f.window, |view, window, cx| {
                let other = view.sidebar_toggle_focus().clone();
                window.focus(&other, cx);
            });
            draw_frames(&mut f.visual);
            support::key_down(&mut f.visual, key, false);
            tab_until_id(&mut f.visual, target);
            support::key_down(&mut f.visual, key, true);
            support::key_up(&mut f.visual, key);
            draw_frames(&mut f.visual);
            assert_nothing_triggered(&f, &format!("event list a ({key} -> {target})"));
        }
    }
}

#[gpui::test]
fn w1_b_held_key_across_settings_escape_back_to_approve_or_decline_does_nothing(
    cx: &mut TestAppContext,
) {
    for key in ["enter", "space"] {
        for target in [APPROVE_ID, DECLINE_ID] {
            let mut f = open_approval_fixture(cx, &format!("w1-b-{key}-{target}"));
            tab_until_id(&mut f.visual, target);
            with_main(&mut f.visual, f.window, |view, window, cx| {
                view.open_settings(Some(SettingsPageId::BasicPreferences), window, cx);
            });
            draw_frames(&mut f.visual);
            // Hold key in settings, Escape returns focus to target, send one repeat, release.
            support::key_down(&mut f.visual, key, false);
            support::press(&mut f.visual, "escape");
            draw_frames(&mut f.visual);
            assert_eq!(focused_id(&mut f.visual).as_deref(), Some(target));
            support::key_down(&mut f.visual, key, true);
            support::key_up(&mut f.visual, key);
            draw_frames(&mut f.visual);
            assert_nothing_triggered(&f, &format!("event list b ({key} -> {target})"));
        }
    }
}

struct ListReturnHarness {
    root_focus: FocusHandle,
    approve_focus: FocusHandle,
    decline_focus: FocusHandle,
    menu: Entity<MenuView>,
    approve_clicks: Rc<Cell<usize>>,
    decline_clicks: Rc<Cell<usize>>,
}

impl ListReturnHarness {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        return_to_approve: bool,
        approve_clicks: Rc<Cell<usize>>,
        decline_clicks: Rc<Cell<usize>>,
    ) -> Self {
        install_focus_origin(cx);
        let open_parts = cx.new(|_| raktar_app::OpenPartsState::new());
        let approve_focus = control_focus_handle(cx);
        let decline_focus = control_focus_handle(cx);
        let menu = cx.new(|cx| MenuView::new(cx, open_parts));
        let target_focus = if return_to_approve {
            approve_focus.clone()
        } else {
            decline_focus.clone()
        };
        let sub = cx.subscribe_in(&menu, window, move |_this, _menu, event, window, cx| {
            if matches!(event, MenuEvent::Selected(_)) {
                window.focus(&target_focus, cx);
            }
        });
        sub.detach();
        menu.update(cx, |m, cx| {
            m.open(vec![MenuEntry::new("Pick")], window, cx);
        });
        Self {
            root_focus: cx.focus_handle(),
            approve_focus,
            decline_focus,
            menu,
            approve_clicks,
            decline_clicks,
        }
    }
}

impl Render for ListReturnHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        let approve_clicks = self.approve_clicks.clone();
        let decline_clicks = self.decline_clicks.clone();
        // Raw controls WITHOUT apply_control_look to also prove W1 covers all on_click controls.
        let approve = div()
            .id("raw-approve")
            .role(Role::Button)
            .track_focus(&self.approve_focus)
            .on_click(move |_: &ClickEvent, _, _| approve_clicks.set(approve_clicks.get() + 1))
            .child("Approve");
        let decline = div()
            .id("raw-decline")
            .role(Role::Button)
            .track_focus(&self.decline_focus)
            .on_click(move |_: &ClickEvent, _, _| decline_clicks.set(decline_clicks.get() + 1))
            .child("Decline");
        with_window_focus_watcher(
            div()
                .id("list-return-root")
                .size_full()
                .bg(rgb(palette.background))
                .track_focus(&self.root_focus)
                .on_key_down(|event, window, cx| {
                    if handle_window_tab(event, window, cx) {
                        cx.stop_propagation();
                    }
                }),
        )
        .child(approve)
        .child(decline)
        .child(self.menu.clone())
    }
}

#[gpui::test]
fn w1_c_list_panel_pick_returning_to_approve_or_decline_ignores_repeat_and_release(
    cx: &mut TestAppContext,
) {
    for key in ["enter", "space"] {
        for return_to_approve in [true, false] {
            cx.update(|app| app.set_global(Theme::light()));
            let approve_clicks = Rc::new(Cell::new(0));
            let decline_clicks = Rc::new(Cell::new(0));
            let a_in = approve_clicks.clone();
            let d_in = decline_clicks.clone();
            let (view, visual) = cx.add_window_view(move |window, cx| {
                ListReturnHarness::new(window, cx, return_to_approve, a_in, d_in)
            });
            support::activate(visual);
            draw_frames(visual);

            // Down highlights row 0, Enter picks row on key down and returns focus to Approve or Decline.
            support::press(visual, "down");
            support::key_down(visual, "enter", false);
            draw_frames(visual);
            let target_handle = view.read_with(visual, |v, _| {
                if return_to_approve {
                    v.approve_focus.clone()
                } else {
                    v.decline_focus.clone()
                }
            });
            assert!(visual.update(|w, _| target_handle.is_focused(w)));

            // Repeat and release of Enter or Space must NOT click the raw on_click control.
            support::key_down(visual, key, true);
            support::key_up(visual, key);
            draw_frames(visual);
            assert_eq!(approve_clicks.get(), 0, "held {key} clicked raw approve");
            assert_eq!(decline_clicks.get(), 0, "held {key} clicked raw decline");

            // A fresh press on the raw control without apply_control_look still clicks once.
            support::press(visual, key);
            draw_frames(visual);
            if return_to_approve {
                assert_eq!(approve_clicks.get(), 1);
            } else {
                assert_eq!(decline_clicks.get(), 1);
            }
        }
    }
}

#[gpui::test]
fn w1_long_press_on_approve_clicks_exactly_once_and_held_space_in_composer_still_types(
    cx: &mut TestAppContext,
) {
    // 1. Long press on Approve: key down, three repeats, key up -> exactly one approve.
    let mut f = open_approval_fixture(cx, "w1-long-press");
    tab_until_id(&mut f.visual, APPROVE_ID);
    support::key_down(&mut f.visual, "enter", false);
    for _ in 0..3 {
        support::key_down(&mut f.visual, "enter", true);
    }
    support::key_up(&mut f.visual, "enter");
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );

    // 2. Held Space in the composer is NOT blocked by the W1 guard and still types spaces.
    let mut c = open_approval_fixture(cx, "w1-composer-space");
    with_main(&mut c.visual, c.window, |view, window, cx| {
        view.replace_composer_text("hi", cx);
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut c.visual);
    let mut space_key = Keystroke::parse("space").expect("space keystroke");
    space_key.key_char = Some(" ".to_string());
    for _ in 0..3 {
        let res = c.visual.update(|w, cx| {
            w.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: space_key.clone(),
                    is_held: true,
                    prefer_character_input: true,
                }),
                cx,
            )
        });
        assert!(
            res.propagate && !res.default_prevented,
            "held Space in composer must not be blocked by W1 guard"
        );
        c.visual.simulate_input(" ");
    }
    support::key_up(&mut c.visual, "space");
    draw_frames(&mut c.visual);
    assert_eq!(
        composer_text(&mut c.visual, c.window).as_deref(),
        Some("hi   "),
        "held Space in composer must keep typing spaces"
    );
    assert_nothing_triggered(&c, "held space in composer");
}

#[gpui::test]
fn w1_c_real_chooser_pick_and_repeat_does_not_change_mode_or_send(cx: &mut TestAppContext) {
    let mut f = open_approval_fixture(cx, "w1-c-chooser");
    let chooser = f
        .visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser");
    f.visual.simulate_click(chooser.center(), Modifiers::none());
    draw_frames(&mut f.visual);
    assert!(
        f.visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
    // Enter picks model on key down. Move focus to Send and send repeat and key up.
    support::key_down(&mut f.visual, "enter", false);
    draw_frames(&mut f.visual);
    tab_until_id(&mut f.visual, SEND_ID);
    support::key_down(&mut f.visual, "enter", true);
    support::key_up(&mut f.visual, "enter");
    draw_frames(&mut f.visual);
    assert_nothing_triggered(&f, "chooser pick repeat on Send");
}
