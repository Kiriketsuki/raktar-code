//! Window and guard tests for X11 held-key detection (issue #624).
//! Covers spec 08 B26 to B28, B33, B60, E10 and spec 12 B5, B32.

mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, ClickEvent, Context, Entity, FocusHandle, KeyDownEvent, Keystroke,
    PlatformInput, Role, TestAppContext, VisualTestContext, Window, div, rgb,
};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::catalog_data::ThreadData;
use raktar_app::control_look::{
    control_focus_handle, handle_window_tab, install_focus_origin, with_window_focus_watcher,
};
use raktar_app::held_key::set_window_held_key_mode;
use raktar_app::held_key_rule::{HeldKeyMode, X11_REPEAT_RELEASE_WINDOW};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::menu::{MenuEntry, MenuEvent, MenuView};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{Theme, palette_for};
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ApprovalDecision, DeleteThreadInput, SendMessageReply, ThreadPhase};
use serde_json::{Value, json};
use support::agent::agent_environment;
use support::composer::{
    ENVIRONMENT_ID, RecordingSendCall, THREAD_ID, TempDir, composer_text, connected_snapshot,
    live_catalog, open_window as open_composer_window, setup_thread as setup_composer_thread,
    wait_send_calls, with_main_view,
};

const ZERO: Duration = Duration::ZERO;
const TAB_LIMIT: usize = 60;
const X11_REPEAT_GAP: Duration = Duration::from_millis(1);
const X11_HOLD_STEP: Duration = Duration::from_millis(33);
const QUICK_DOUBLE_TAP_GAP: Duration = Duration::from_millis(45);
const RELEASE_CONFIRM_WAIT: Duration = Duration::from_millis(25);
const APPROVE_ID: &str = "timeline-approval-approve-req-1";
const DECLINE_ID: &str = "timeline-approval-decline-req-1";
const SEND_ID: &str = "composer-send";
const DIALOG_CONFIRM_ID: &str = "dialog-confirm";

#[derive(Clone, Copy)]
enum RepeatStyle {
    /// GPUI X11 coalesced same-batch repeat: KeyDown(false) with no KeyUp between presses.
    X11Coalesced,
    /// GPUI X11 split-batch repeat: synthetic KeyUp followed 1 ms later by KeyDown(false).
    X11SplitRelease,
    /// Wayland, Windows and macOS repeat: KeyDown(true) with no KeyUp between presses.
    NativeFlag,
}

impl RepeatStyle {
    const ALL: [Self; 3] = [Self::X11Coalesced, Self::X11SplitRelease, Self::NativeFlag];

    fn mode(self) -> HeldKeyMode {
        match self {
            Self::X11Coalesced | Self::X11SplitRelease => HeldKeyMode::X11,
            Self::NativeFlag => HeldKeyMode::NativeFlag,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::X11Coalesced => "x11-coalesced",
            Self::X11SplitRelease => "x11-split-release",
            Self::NativeFlag => "native-flag",
        }
    }
}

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
struct RecordingDeleteCall {
    calls: Mutex<Vec<(String, DeleteThreadInput)>>,
}

impl RecordingDeleteCall {
    fn len(&self) -> usize {
        self.calls.lock().expect("delete calls").len()
    }
}

impl DeleteThreadCall for RecordingDeleteCall {
    fn start_delete_thread(&self, command_id: String, input: DeleteThreadInput) {
        self.calls
            .lock()
            .expect("delete calls")
            .push((command_id, input));
    }
}

struct ThreadFixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    answers: AnswerCalls,
    send_call: Arc<RecordingSendCall>,
    delete_call: Arc<RecordingDeleteCall>,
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

fn advance(visual: &mut VisualTestContext, duration: Duration) {
    visual.executor().advance_clock(duration);
    visual.run_until_parked();
}

fn set_mode(visual: &mut VisualTestContext, mode: HeldKeyMode) {
    visual.update(|window, cx| set_window_held_key_mode(window, mode, cx));
}

fn send_repeat(visual: &mut VisualTestContext, key: &'static str, style: RepeatStyle) {
    match style {
        RepeatStyle::X11Coalesced => {
            advance(visual, X11_HOLD_STEP);
            support::key_down(visual, key, false);
        }
        RepeatStyle::X11SplitRelease => {
            advance(visual, X11_HOLD_STEP);
            support::key_up(visual, key);
            advance(visual, X11_REPEAT_GAP);
            support::key_down(visual, key, false);
        }
        RepeatStyle::NativeFlag => {
            advance(visual, X11_HOLD_STEP);
            support::key_down(visual, key, true);
        }
    }
}

fn release_and_confirm(visual: &mut VisualTestContext, key: &'static str) {
    support::key_up(visual, key);
    advance(visual, RELEASE_CONFIRM_WAIT);
    draw_frames(visual);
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

fn open_approval_fixture(cx: &mut TestAppContext, name: &str, mode: HeldKeyMode) -> ThreadFixture {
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
    set_mode(&mut visual, mode);

    let answers: AnswerCalls = Rc::new(RefCell::new(Vec::new()));
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    let delete_call = Arc::new(RecordingDeleteCall::default());
    let data = ThreadData {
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
        view.set_delete_call(delete_call.clone());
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
        delete_call,
    }
}

fn collect_rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn has_direct_is_held_field_read(code: &str) -> bool {
    for line in code.lines() {
        let code_part = line.split("//").next().unwrap_or("");
        let mut rest = code_part;
        while let Some(pos) = rest.find(".is_held") {
            let after = &rest[pos + ".is_held".len()..];
            let next = after.chars().next();
            let is_method_or_longer = matches!(next, Some('(' | '_'))
                || next.is_some_and(|ch| ch.is_ascii_alphanumeric());
            if !is_method_or_longer {
                return true;
            }
            rest = after;
        }
        if code_part.contains("KeyDownEvent") && code_part.contains("is_held") {
            return true;
        }
    }
    false
}

#[test]
fn guard_no_production_file_reads_is_held_by_hand() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rust_files(&src_dir, &mut files);
    assert!(!files.is_empty());
    for path in files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "held_key.rs" || name.ends_with("_tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("read source file");
        let prod = source.split("#[cfg(test)]").next().unwrap_or(&source);
        assert!(
            !has_direct_is_held_field_read(prod),
            "{} reads KeyDownEvent.is_held by hand; use held_key::key_event_is_held",
            path.display()
        );
    }
}

#[gpui::test]
fn x11_and_native_held_key_tabbed_to_approve_decline_or_send_does_nothing(cx: &mut TestAppContext) {
    for style in RepeatStyle::ALL {
        for key in ["space", "enter"] {
            for target in [APPROVE_ID, DECLINE_ID, SEND_ID] {
                let mut f = open_approval_fixture(
                    cx,
                    &format!("x11-{}-{key}-{target}", style.label()),
                    style.mode(),
                );
                with_main(&mut f.visual, f.window, |view, window, cx| {
                    let other = view.sidebar_toggle_focus().clone();
                    window.focus(&other, cx);
                });
                draw_frames(&mut f.visual);
                support::key_down(&mut f.visual, key, false);
                tab_until_id(&mut f.visual, target);
                send_repeat(&mut f.visual, key, style);
                send_repeat(&mut f.visual, key, style);
                release_and_confirm(&mut f.visual, key);
                assert!(
                    f.answers.borrow().is_empty(),
                    "{} {key} -> {target}: unexpected approval calls",
                    style.label()
                );
                assert!(
                    f.send_call.requests().is_empty(),
                    "{} {key} -> {target}: unexpected send calls",
                    style.label()
                );
            }
        }
    }
}

#[gpui::test]
fn x11_false_release_on_approve_does_not_act_and_real_release_acts_once(cx: &mut TestAppContext) {
    // 1. Long press on Approve with X11 split-batch false releases: acts 0 times while held,
    // then acts once after the real release confirms.
    let mut f = open_approval_fixture(cx, "x11-long-press-approve", HeldKeyMode::X11);
    tab_until_id(&mut f.visual, APPROVE_ID);
    support::key_down(&mut f.visual, "space", false);
    for _ in 0..3 {
        send_repeat(&mut f.visual, "space", RepeatStyle::X11SplitRelease);
        draw_frames(&mut f.visual);
        assert!(
            f.answers.borrow().is_empty(),
            "Approve must not fire on an X11 false release while Space is still held"
        );
    }
    release_and_confirm(&mut f.visual, "space");
    assert_eq!(f.answers.borrow().len(), 1);
    assert_eq!(
        f.answers.borrow()[0].input.decision,
        ApprovalDecision::Approve
    );

    // 2. Holding Space on Approve, surviving false releases, then Tabbing away before real
    // release never approves.
    let mut abort = open_approval_fixture(cx, "x11-abort-approve", HeldKeyMode::X11);
    tab_until_id(&mut abort.visual, APPROVE_ID);
    support::key_down(&mut abort.visual, "space", false);
    send_repeat(&mut abort.visual, "space", RepeatStyle::X11SplitRelease);
    draw_frames(&mut abort.visual);
    assert!(abort.answers.borrow().is_empty());
    support::press(&mut abort.visual, "tab");
    draw_frames(&mut abort.visual);
    release_and_confirm(&mut abort.visual, "space");
    assert!(
        abort.answers.borrow().is_empty(),
        "tabbing away before real release must cancel Space activation on X11"
    );

    // 3. Long press on Decline with coalesced X11 repeats acts once on real release.
    let mut decline = open_approval_fixture(cx, "x11-long-press-decline", HeldKeyMode::X11);
    tab_until_id(&mut decline.visual, DECLINE_ID);
    support::key_down(&mut decline.visual, "enter", false);
    send_repeat(&mut decline.visual, "enter", RepeatStyle::X11Coalesced);
    send_repeat(&mut decline.visual, "enter", RepeatStyle::X11Coalesced);
    assert!(decline.answers.borrow().is_empty());
    release_and_confirm(&mut decline.visual, "enter");
    assert_eq!(decline.answers.borrow().len(), 1);
    assert_eq!(
        decline.answers.borrow()[0].input.decision,
        ApprovalDecision::Decline
    );
}

#[gpui::test]
fn x11_and_native_held_enter_or_space_never_confirms_delete_dialog(cx: &mut TestAppContext) {
    for style in RepeatStyle::ALL {
        for key in ["enter", "space"] {
            let mut f = open_approval_fixture(
                cx,
                &format!("x11-delete-{}-{key}", style.label()),
                style.mode(),
            );
            with_main(&mut f.visual, f.window, |view, window, cx| {
                view.request_thread_delete(THREAD_ID, window, cx);
            });
            draw_frames(&mut f.visual);
            assert!(with_main(&mut f.visual, f.window, |view, _, cx| {
                view.is_delete_dialog_open(cx)
            }));

            // Hold key on Cancel, Tab to Confirm, emit repeats, release -> never deletes.
            support::key_down(&mut f.visual, key, false);
            tab_until_id(&mut f.visual, DIALOG_CONFIRM_ID);
            send_repeat(&mut f.visual, key, style);
            send_repeat(&mut f.visual, key, style);
            release_and_confirm(&mut f.visual, key);
            assert_eq!(
                f.delete_call.len(),
                0,
                "{} held {key} must never confirm thread delete",
                style.label()
            );

            // A fresh real press after a pause confirms exactly once.
            advance(&mut f.visual, QUICK_DOUBLE_TAP_GAP);
            support::key_down(&mut f.visual, key, false);
            if matches!(style, RepeatStyle::X11SplitRelease) {
                send_repeat(&mut f.visual, key, style);
                assert_eq!(
                    f.delete_call.len(),
                    0,
                    "false release on delete confirm must not delete while held"
                );
            }
            release_and_confirm(&mut f.visual, key);
            assert_eq!(
                f.delete_call.len(),
                1,
                "{} fresh {key} must confirm delete once",
                style.label()
            );
        }
    }
}

#[gpui::test]
fn x11_composer_held_enter_sends_once_quick_double_enter_sends_twice_and_typing_works(
    cx: &mut TestAppContext,
) {
    for style in RepeatStyle::ALL {
        let (dir, window, mut visual) =
            open_composer_window(cx, &format!("x11-comp-{}", style.label()), |_| {});
        set_mode(&mut visual, style.mode());
        setup_composer_thread(&mut visual, window, json!({"runs": [], "items": []}));
        let call = Arc::new(RecordingSendCall::new(dir.path()));
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.set_send_call(call.clone());
        });

        // 1. Held Enter in composer sends once, ignoring X11 or native repeats.
        visual.simulate_input("first");
        support::draw(&mut visual);
        support::key_down(&mut visual, "enter", false);
        let first_req = wait_send_calls(&mut visual, window, &call, 1);
        assert_eq!(first_req[0].1.text, "first");
        let cmd_id = first_req[0].0.clone();
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_send_result(&cmd_id, Ok(SendMessageReply { cursor: 1 }), cx);
            view.replace_composer_text("second", cx);
        });
        support::draw(&mut visual);
        send_repeat(&mut visual, "enter", style);
        support::draw(&mut visual);
        assert_eq!(
            call.requests().len(),
            1,
            "{} held Enter repeat must not send the second text",
            style.label()
        );
        release_and_confirm(&mut visual, "enter");

        // 2. A quick real second press of Enter (> 20 ms after release) sends the second text.
        advance(&mut visual, QUICK_DOUBLE_TAP_GAP);
        support::key_down(&mut visual, "enter", false);
        release_and_confirm(&mut visual, "enter");
        let two_reqs = wait_send_calls(&mut visual, window, &call, 2);
        assert_eq!(two_reqs[1].1.text, "second");
        let cmd2 = two_reqs[1].0.clone();
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_send_result(&cmd2, Ok(SendMessageReply { cursor: 2 }), cx);
        });

        // 3. Held Space, held letter and held Left arrow still type and move in the composer.
        visual.simulate_input("ab");
        support::draw(&mut visual);
        let mut space_key = Keystroke::parse("space").expect("space");
        space_key.key_char = Some(" ".to_string());
        for i in 0..3 {
            if i > 0 && matches!(style, RepeatStyle::X11SplitRelease) {
                support::key_up(&mut visual, "space");
                advance(&mut visual, X11_REPEAT_GAP);
            } else if i > 0 {
                advance(&mut visual, X11_HOLD_STEP);
            }
            let res = visual.update(|w, cx| {
                w.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: space_key.clone(),
                        is_held: i > 0 && matches!(style, RepeatStyle::NativeFlag),
                        prefer_character_input: true,
                    }),
                    cx,
                )
            });
            assert!(res.propagate && !res.default_prevented);
            visual.simulate_input(" ");
        }
        support::key_up(&mut visual, "space");
        let mut letter_key = Keystroke::parse("x").expect("letter x");
        letter_key.key_char = Some("x".to_string());
        for i in 0..2 {
            if i > 0 && matches!(style, RepeatStyle::X11SplitRelease) {
                support::key_up(&mut visual, "x");
                advance(&mut visual, X11_REPEAT_GAP);
            } else if i > 0 {
                advance(&mut visual, X11_HOLD_STEP);
            }
            let res = visual.update(|w, cx| {
                w.dispatch_event(
                    PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: letter_key.clone(),
                        is_held: i > 0 && matches!(style, RepeatStyle::NativeFlag),
                        prefer_character_input: true,
                    }),
                    cx,
                )
            });
            assert!(res.propagate && !res.default_prevented);
            visual.simulate_input("x");
        }
        support::key_up(&mut visual, "x");
        support::key_down(&mut visual, "left", false);
        send_repeat(&mut visual, "left", style);
        support::key_up(&mut visual, "left");
        visual.simulate_input("!");
        support::draw(&mut visual);
        assert_eq!(
            composer_text(&mut visual, window).as_deref(),
            Some("ab   !xx"),
            "{} held space, letter and left arrow must keep working in composer",
            style.label()
        );
    }
}

struct ListHarness {
    root_focus: FocusHandle,
    approve_focus: FocusHandle,
    menu: Entity<MenuView>,
    approve_clicks: Rc<Cell<usize>>,
}

impl ListHarness {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        picks: Rc<RefCell<Vec<usize>>>,
        approve_clicks: Rc<Cell<usize>>,
    ) -> Self {
        install_focus_origin(cx);
        let open_parts = cx.new(|_| raktar_app::OpenPartsState::new());
        let approve_focus = control_focus_handle(cx);
        let menu = cx.new(|cx| MenuView::new(cx, open_parts));
        let target = approve_focus.clone();
        let picks_in = Rc::clone(&picks);
        let sub = cx.subscribe_in(&menu, window, move |_this, _menu, event, window, cx| {
            if let MenuEvent::Selected(index) = event {
                picks_in.borrow_mut().push(*index);
                window.focus(&target, cx);
            }
        });
        sub.detach();
        Self {
            root_focus: cx.focus_handle(),
            approve_focus,
            menu,
            approve_clicks,
        }
    }

    fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu.update(cx, |m, cx| {
            m.open(
                vec![
                    MenuEntry::new("One"),
                    MenuEntry::new("Two"),
                    MenuEntry::new("Three"),
                ],
                window,
                cx,
            );
        });
    }
}

impl Render for ListHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        let clicks = self.approve_clicks.clone();
        let approve = div()
            .id("list-approve")
            .role(Role::Button)
            .track_focus(&self.approve_focus)
            .on_click(move |_: &ClickEvent, _, _| clicks.set(clicks.get() + 1))
            .child("Approve");
        with_window_focus_watcher(
            div()
                .id("x11-list-root")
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
fn x11_and_native_list_held_arrows_move_held_enter_ignored_and_double_press_works(
    cx: &mut TestAppContext,
) {
    assert!(QUICK_DOUBLE_TAP_GAP > X11_REPEAT_RELEASE_WINDOW);
    for style in RepeatStyle::ALL {
        cx.update(|app| app.set_global(Theme::light()));
        let picks = Rc::new(RefCell::new(Vec::new()));
        let approve_clicks = Rc::new(Cell::new(0));
        let p_in = Rc::clone(&picks);
        let a_in = Rc::clone(&approve_clicks);
        let (view, visual) =
            cx.add_window_view(move |window, cx| ListHarness::new(window, cx, p_in, a_in));
        support::activate(visual);
        set_mode(visual, style.mode());
        view.update_in(visual, |v, w, cx| v.open_menu(w, cx));
        draw_frames(visual);

        // Held Down arrow moves across rows (row 0 -> row 1 -> row 2).
        support::key_down(visual, "down", false);
        send_repeat(visual, "down", style);
        send_repeat(visual, "down", style);
        support::key_up(visual, "down");
        draw_frames(visual);

        // Enter picks row 2 and moves focus to Approve; held repeats must NOT click Approve.
        support::key_down(visual, "enter", false);
        draw_frames(visual);
        assert_eq!(*picks.borrow(), vec![2]);
        send_repeat(visual, "enter", style);
        send_repeat(visual, "enter", style);
        release_and_confirm(visual, "enter");
        assert_eq!(
            approve_clicks.get(),
            0,
            "{} held Enter after list pick must not click Approve",
            style.label()
        );

        // Quick double press of Enter (> 20 ms apart) picks cleanly twice.
        view.update_in(visual, |v, w, cx| v.open_menu(w, cx));
        draw_frames(visual);
        support::press(visual, "down");
        advance(visual, QUICK_DOUBLE_TAP_GAP);
        support::key_down(visual, "enter", false);
        release_and_confirm(visual, "enter");
        assert_eq!(*picks.borrow(), vec![2, 0]);

        view.update_in(visual, |v, w, cx| v.open_menu(w, cx));
        draw_frames(visual);
        support::press(visual, "down");
        advance(visual, QUICK_DOUBLE_TAP_GAP);
        support::key_down(visual, "enter", false);
        release_and_confirm(visual, "enter");
        assert_eq!(*picks.borrow(), vec![2, 0, 0]);
    }
}
