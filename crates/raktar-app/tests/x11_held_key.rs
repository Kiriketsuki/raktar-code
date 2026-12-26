//! Window integration tests for the X11 held-key rule (issue #624, 08 B60, 08 E10, spec 12).

mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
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
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{Theme, palette_for};
use raktar_app::window_frame::set_window_system_override;
use raktar_app::window_frame_rule::WindowSystem;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::x11_held_key_rule::SPLIT_REPEAT_MAX_MS;
use raktar_client::{ApprovalDecision, ThreadPhase};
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

struct ThreadFixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    answers: AnswerCalls,
    send_call: Arc<RecordingSendCall>,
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

fn approval_thread_data() -> ThreadData {
    ThreadData {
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
    }
}

fn open_fixture(cx: &mut TestAppContext, name: &str, system: WindowSystem) -> ThreadFixture {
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
        set_window_system_override(app, Some(system));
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
        view.apply_catalog_data(live_catalog(&[THREAD_ID]), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENVIRONMENT_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(approval_thread_data()), cx);
        view.replace_composer_text("Hold guard message", cx);
    });
    draw_frames(&mut visual);
    ThreadFixture {
        _dir: dir,
        window,
        visual,
        answers,
        send_call,
    }
}

#[gpui::test]
fn x11_held_return_in_composer_sends_once_with_no_repeat_notices(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-composer-hold", WindowSystem::X11);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut f.visual);
    // Real X11 stream: 15 KeyDown(is_held=false) followed by 1 KeyUp.
    support::key_down(&mut f.visual, "enter", false);
    for _ in 0..14 {
        f.visual
            .background_executor
            .advance_clock(Duration::from_millis(40));
        support::key_down(&mut f.visual, "enter", false);
    }
    support::key_up(&mut f.visual, "enter");
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1, "B24 should decline once");
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
    let notices = with_main(&mut f.visual, f.window, |view, _, cx| {
        view.notice_ids(cx).len()
    });
    assert_eq!(notices, 0, "held Return repeats must not push B36 notices");
}

#[gpui::test]
fn x11_long_press_on_approve_gives_exactly_one_approval(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-long-approve", WindowSystem::X11);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut f.visual);
    for _ in 0..2 {
        support::press(&mut f.visual, "shift-tab");
        draw_frames(&mut f.visual);
    }
    assert_eq!(
        focused_id(&mut f.visual).as_deref(),
        Some(APPROVE_ID),
        "Shift+Tab x2 from composer must reach Approve"
    );
    support::key_down(&mut f.visual, "space", false);
    for _ in 0..14 {
        f.visual
            .background_executor
            .advance_clock(Duration::from_millis(40));
        support::key_down(&mut f.visual, "space", false);
    }
    assert!(
        f.answers.borrow().is_empty(),
        "Approve must not fire during hold"
    );
    support::key_up(&mut f.visual, "space");
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );
}

#[gpui::test]
fn x11_shift_and_modifier_release_keep_key_identity_in_window(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-shift-release", WindowSystem::X11);
    let check_held = |visual: &mut VisualTestContext, key: &'static str| {
        support::key_down(visual, key, false);
        let ev = KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("keystroke"),
            is_held: false,
            prefer_character_input: false,
        };
        visual.update(|window, cx| raktar_app::x11_held_key::is_key_held(&ev, window, cx))
    };
    // Hold '!' (Shift+1), release Shift -> repeats arrive as '1', then KeyUp('1').
    let first = check_held(&mut f.visual, "!");
    let repeat = check_held(&mut f.visual, "1");
    support::key_up(&mut f.visual, "1");
    f.visual
        .background_executor
        .advance_clock(Duration::from_millis(SPLIT_REPEAT_MAX_MS + 10));
    let fresh = check_held(&mut f.visual, "1");
    assert_eq!(vec![first, repeat, fresh], vec![false, true, false]);
}

#[gpui::test]
fn x11_chooser_pick_held_enter_does_not_send_on_composer_or_send_button(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-chooser-hold", WindowSystem::X11);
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
    // Enter picks model on KeyDown and returns focus. X11 repeats arrive with is_held=false.
    support::key_down(&mut f.visual, "enter", false);
    draw_frames(&mut f.visual);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut f.visual);
    for _ in 0..5 {
        f.visual
            .background_executor
            .advance_clock(Duration::from_millis(40));
        support::key_down(&mut f.visual, "enter", false);
    }
    support::key_up(&mut f.visual, "enter");
    draw_frames(&mut f.visual);
    assert!(f.answers.borrow().is_empty());
    assert!(f.send_call.requests().is_empty());
}

#[gpui::test]
fn x11_split_poll_repeat_is_ignored_on_approve_and_send(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-split-poll", WindowSystem::X11);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        let other = view.sidebar_toggle_focus().clone();
        window.focus(&other, cx);
    });
    draw_frames(&mut f.visual);
    support::key_down(&mut f.visual, "space", false);
    tab_until_id(&mut f.visual, APPROVE_ID);
    // Split poll: KeyUp then KeyDown 5 ms later in same frame with is_held=false.
    support::key_up(&mut f.visual, "space");
    f.visual
        .background_executor
        .advance_clock(Duration::from_millis(5));
    support::key_down(&mut f.visual, "space", false);
    support::key_up(&mut f.visual, "space");
    draw_frames(&mut f.visual);
    assert!(
        f.answers.borrow().is_empty(),
        "split-poll repeat on Approve must not approve"
    );
    // Also verify Send button ignores split-poll Enter.
    tab_until_id(&mut f.visual, SEND_ID);
    support::key_down(&mut f.visual, "enter", false);
    support::key_up(&mut f.visual, "enter");
    f.visual
        .background_executor
        .advance_clock(Duration::from_millis(5));
    support::key_down(&mut f.visual, "enter", false);
    support::key_up(&mut f.visual, "enter");
    draw_frames(&mut f.visual);
    assert!(f.send_call.requests().is_empty());
}

struct ButtonPairHarness {
    root_focus: FocusHandle,
    approve_focus: FocusHandle,
    menu: Entity<MenuView>,
    clicks: Rc<Cell<usize>>,
}

impl ButtonPairHarness {
    fn new(window: &mut Window, cx: &mut Context<Self>, clicks: Rc<Cell<usize>>) -> Self {
        install_focus_origin(cx);
        let open_parts = cx.new(|_| raktar_app::OpenPartsState::new());
        let approve_focus = control_focus_handle(cx);
        let menu = cx.new(|cx| MenuView::new(cx, open_parts));
        let target = approve_focus.clone();
        let sub = cx.subscribe_in(&menu, window, move |_, _, event, window, cx| {
            if matches!(event, MenuEvent::Selected(_)) {
                window.focus(&target, cx);
            }
        });
        sub.detach();
        menu.update(cx, |m, cx| {
            m.open(vec![MenuEntry::new("Pick")], window, cx);
        });
        Self {
            root_focus: cx.focus_handle(),
            approve_focus,
            menu,
            clicks,
        }
    }
}

impl Render for ButtonPairHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        let clicks = self.clicks.clone();
        let approve = div()
            .id("raw-approve")
            .role(Role::Button)
            .track_focus(&self.approve_focus)
            .on_click(move |_: &ClickEvent, _, _| clicks.set(clicks.get() + 1))
            .child("Approve");
        with_window_focus_watcher(
            div()
                .id("pair-root")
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
        .child(self.menu.clone())
    }
}

#[gpui::test]
fn x11_menu_pick_focus_change_ignores_repeats_and_fast_double_press_still_counts_as_two(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        app.set_global(Theme::light());
        set_window_system_override(app, Some(WindowSystem::X11));
    });
    let clicks = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let (view, visual) = cx.add_window_view(move |w, cx| ButtonPairHarness::new(w, cx, clicks_in));
    support::activate(visual);
    draw_frames(visual);

    // Pick menu row on KeyDown("enter"), returning focus to Approve.
    support::press(visual, "down");
    support::key_down(visual, "enter", false);
    draw_frames(visual);
    let approve = view.read_with(visual, |v, _| v.approve_focus.clone());
    assert!(visual.update(|w, _| approve.is_focused(w)));

    // X11 repeats with is_held=false and release must do nothing.
    for _ in 0..3 {
        visual
            .background_executor
            .advance_clock(Duration::from_millis(40));
        support::key_down(visual, "enter", false);
    }
    support::key_up(visual, "enter");
    draw_frames(visual);
    assert_eq!(clicks.get(), 0, "held key after focus change must not fire");

    // Two quick separate presses (> SPLIT_REPEAT_MAX_MS) with NO drawn frame between them count as two.
    visual
        .background_executor
        .advance_clock(Duration::from_millis(50));
    support::press(visual, "enter");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(SPLIT_REPEAT_MAX_MS + 10));
    support::press(visual, "enter");
    assert_eq!(
        clicks.get(),
        2,
        "two quick separate presses must count as two"
    );
}

#[gpui::test]
fn x11_held_text_keys_still_repeat_in_composer(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-text-repeat", WindowSystem::X11);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        view.replace_composer_text("ab", cx);
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut f.visual);

    // Held letter 'x' and held Space still insert characters on X11.
    for (key_name, ch) in [("x", "x"), ("space", " ")] {
        let mut stroke = Keystroke::parse(key_name).expect("keystroke");
        stroke.key_char = Some(ch.to_string());
        for _ in 0..3 {
            let res = f.visual.update(|w, cx| {
                w.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: stroke.clone(),
                        is_held: false,
                        prefer_character_input: true,
                    }),
                    cx,
                )
            });
            assert!(res.propagate && !res.default_prevented);
            f.visual.simulate_input(ch);
        }
        support::key_up(&mut f.visual, key_name);
    }
    draw_frames(&mut f.visual);
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some("abxxx   ")
    );

    // Held Backspace repeats and deletes 3 spaces.
    for _ in 0..3 {
        support::key_down(&mut f.visual, "backspace", false);
    }
    support::key_up(&mut f.visual, "backspace");
    draw_frames(&mut f.visual);
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some("abxxx")
    );

    // Held Left arrow moves cursor 3 times, then held Delete deletes 3 'x' chars.
    for _ in 0..3 {
        support::key_down(&mut f.visual, "left", false);
    }
    support::key_up(&mut f.visual, "left");
    for _ in 0..3 {
        support::key_down(&mut f.visual, "delete", false);
    }
    support::key_up(&mut f.visual, "delete");
    draw_frames(&mut f.visual);
    assert_eq!(
        composer_text(&mut f.visual, f.window).as_deref(),
        Some("ab")
    );
}

#[gpui::test]
fn x11_window_blur_clears_lost_key_up_so_next_press_acts(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "x11-blur-reset", WindowSystem::X11);
    tab_until_id(&mut f.visual, DECLINE_ID);
    // KeyDown with no KeyUp (lost while window blurred).
    support::key_down(&mut f.visual, "space", false);
    f.visual.deactivate_window();
    draw_frames(&mut f.visual);
    support::activate(&mut f.visual);
    draw_frames(&mut f.visual);

    // Reactivation returns focus to composer, so Tab back to Decline without touching Space.
    tab_until_id(&mut f.visual, DECLINE_ID);
    // Fresh press after refocus must NOT be treated as held.
    support::press(&mut f.visual, "space");
    draw_frames(&mut f.visual);
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
}

#[gpui::test]
fn non_x11_platforms_keep_platform_is_held_unchanged(cx: &mut TestAppContext) {
    let mut f = open_fixture(cx, "wayland-unchanged", WindowSystem::Wayland);
    with_main(&mut f.visual, f.window, |view, window, cx| {
        let composer = view.composer_view().expect("composer");
        composer.update(cx, |comp, cx| comp.focus(window, cx));
    });
    draw_frames(&mut f.visual);
    // On Wayland, a second KeyDown(is_held=false) without KeyUp is NOT rewritten by the X11 rule.
    support::key_down(&mut f.visual, "space", false);
    support::key_down(&mut f.visual, "space", false);
    let ev = KeyDownEvent {
        keystroke: Keystroke::parse("space").expect("keystroke"),
        is_held: false,
        prefer_character_input: false,
    };
    let seen_held = f
        .visual
        .update(|window, cx| raktar_app::x11_held_key::is_key_held(&ev, window, cx));
    assert!(!seen_held, "Wayland must read event.is_held untouched");
}
